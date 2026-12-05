//! File and image fields for an application `forms.rs`.
//!
//! [`bind_media`] checks every field and writes nothing. [`finish_media`]
//! stages new ids, polls the database future, and then commits or aborts the
//! storage batch. Those are two steps. A database rollback does not reach the
//! storage backend unless this function aborts the staged ids. Storage
//! `commit` cannot roll the database back, and a failed delete stays listed on
//! [`fexu_storage::CommitReport`].

use std::future::Future;

use fexu_storage::{
    prepare_media, read_multipart, AbortReport, CommitReport, FieldSpec, ImageLimits, IncomingFile,
    MediaKind, MediaPolicy, MediaRef, MultipartError, Storage, StorageAccess, StorageError,
    UploadPlan, MULTIPART_BODY_LIMIT,
};
use uuid::Uuid;

use crate::{escape, media_field_errors, FormErrors};

/// One file or image field. Build it with [`MediaField::file`] or [`MediaField::image`].
pub struct MediaField<'a> {
    name: &'a str,
    kind: MediaKind,
    required: bool,
    readonly: bool,
    existing: Option<MediaRef>,
    clear: bool,
    limits: Option<ImageLimits>,
    incoming: Option<IncomingFile<'a>>,
}

impl<'a> MediaField<'a> {
    pub fn file(name: &'a str) -> Self {
        Self::new(name, MediaKind::File)
    }

    pub fn image(name: &'a str) -> Self {
        Self::new(name, MediaKind::Image)
    }

    fn new(name: &'a str, kind: MediaKind) -> Self {
        Self {
            name,
            kind,
            required: false,
            readonly: false,
            existing: None,
            clear: false,
            limits: None,
            incoming: None,
        }
    }

    pub fn required(mut self) -> Self {
        self.required = true;
        self
    }

    pub fn readonly(mut self) -> Self {
        self.readonly = true;
        self
    }

    pub fn existing(mut self, media: MediaRef) -> Self {
        self.existing = Some(media);
        self
    }

    pub fn clear(mut self) -> Self {
        self.clear = true;
        self
    }

    /// Pixel limits for this image field. File fields ignore them.
    pub fn limits(mut self, limits: ImageLimits) -> Self {
        self.limits = Some(limits);
        self
    }

    pub fn upload(
        mut self,
        original_name: &'a str,
        declared_type: Option<&'a str>,
        bytes: &'a [u8],
    ) -> Self {
        self.incoming = Some(IncomingFile {
            original_name,
            declared_type,
            bytes,
        });
        self
    }
}

/// Validates the fields. No file is created or deleted.
pub fn bind_media(
    actor: Uuid,
    owner: Uuid,
    access: &impl StorageAccess,
    policy: &MediaPolicy,
    fields: &[MediaField<'_>],
) -> Result<UploadPlan, FormErrors> {
    let specs: Vec<FieldSpec<'_>> = fields
        .iter()
        .map(|field| FieldSpec {
            name: field.name,
            kind: field.kind,
            required: field.required,
            readonly: field.readonly,
            existing: field.existing,
            clear: field.clear,
            image_limits: field.limits,
            incoming: field.incoming.as_ref().map(|incoming| IncomingFile {
                original_name: incoming.original_name,
                declared_type: incoming.declared_type,
                bytes: incoming.bytes,
            }),
        })
        .collect();
    prepare_media(actor, owner, access, policy, &specs).map_err(media_field_errors)
}

/// Validate explicit media columns of a derived model form without writing bytes.
///
/// The allowlist is trusted application configuration. Existing references must
/// come from the authorized model, never submitted IDs.
pub fn bind_model_media<M: fexu_core::FexuModel>(
    actor: Uuid,
    owner: Uuid,
    access: &impl StorageAccess,
    policy: &MediaPolicy,
    fields: &[MediaField<'_>],
    allow: &[&str],
    mode: crate::SubmitMode,
) -> Result<UploadPlan, FormErrors> {
    let mut errors = FormErrors::default();
    let admin = M::admin_meta().map(|meta| meta.fields).unwrap_or(&[]);
    let specs = crate::model_fields(M::columns(), admin, allow).map_err(|error| {
        let mut errors = FormErrors::default();
        errors.push("", error.code);
        errors
    })?;
    for field in fields {
        if !allow.contains(&field.name) {
            errors.push(field.name, "validation.readonly");
        }
    }
    let mut checked = Vec::new();
    for spec in specs {
        let mut matching = fields.iter().filter(|field| field.name == spec.name);
        let Some(field) = matching.next() else {
            errors.push(spec.name, "validation.required");
            continue;
        };
        if matching.next().is_some() {
            errors.push(spec.name, "validation.duplicate");
            continue;
        }
        let writable = M::field_contracts()
            .iter()
            .find(|contract| contract.column == spec.name)
            .is_some_and(|contract| {
                contract.api_read
                    && if mode == crate::SubmitMode::Create {
                        contract.in_create
                    } else {
                        contract.in_update
                    }
            });
        if spec.kind != fexu_core::ColumnKind::Uuid || !writable {
            errors.push(spec.name, "validation.readonly");
            continue;
        }
        if mode == crate::SubmitMode::Create && field.existing.is_some() {
            errors.push(spec.name, "validation.upload");
        }
        checked.push(MediaField {
            name: field.name,
            kind: field.kind,
            required: field.required || spec.required,
            readonly: field.readonly,
            existing: field.existing,
            clear: field.clear,
            limits: field.limits,
            incoming: field.incoming.as_ref().map(|incoming| IncomingFile {
                original_name: incoming.original_name,
                declared_type: incoming.declared_type,
                bytes: incoming.bytes,
            }),
        });
    }
    if !errors.is_empty() {
        return Err(errors);
    }
    bind_media(actor, owner, access, policy, &checked)
}

/// A parsed multipart body. File bytes stay here until [`bind_media`] accepts them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MediaParts {
    pub text: Vec<(String, String)>,
    pub files: Vec<MediaPart>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MediaPart {
    pub field: String,
    pub original_name: String,
    pub declared_type: Option<String>,
    pub bytes: Vec<u8>,
}

impl MediaParts {
    pub fn text(&self, field: &str) -> Option<&str> {
        self.text
            .iter()
            .find(|(name, _)| name == field)
            .map(|(_, value)| value.as_str())
    }

    pub fn file(&self, field: &str) -> Option<&MediaPart> {
        self.files.iter().find(|file| file.field == field)
    }

    /// `{field}__clear` is `1` or `true`.
    pub fn cleared(&self, field: &str) -> bool {
        let name = format!("{field}__clear");
        matches!(self.text(&name), Some("1" | "true"))
    }
}

/// Reads `multipart/form-data` without writing a file.
///
/// `max_bytes` and [`MULTIPART_BODY_LIMIT`] both apply. Duplicate names are
/// `validation.duplicate`. A path-like filename is `validation.upload_name`.
pub fn read_media_parts(
    content_type: &str,
    body: &[u8],
    max_bytes: usize,
) -> Result<MediaParts, FormErrors> {
    if body.len() > max_bytes || body.len() > MULTIPART_BODY_LIMIT {
        let mut errors = FormErrors::default();
        errors.push_form("validation.upload_size");
        return Err(errors);
    }
    let parts = match read_multipart(content_type, body) {
        Ok(parts) => parts,
        Err(error) => return Err(multipart_error(error)),
    };
    let mut text = Vec::new();
    let mut files = Vec::new();
    for part in parts {
        if let Some(filename) = part.filename {
            files.push(MediaPart {
                field: part.name,
                original_name: filename,
                declared_type: part.declared_type,
                bytes: part.bytes,
            });
            continue;
        }
        let value = String::from_utf8(part.bytes).map_err(|_| {
            let mut errors = FormErrors::default();
            errors.push(&part.name, "validation.upload");
            errors
        })?;
        text.push((part.name, value));
    }
    Ok(MediaParts { text, files })
}

/// Split parsed multipart input into scalar values and trusted media fields.
///
/// Supply field definitions without uploads or clear requests, including
/// current references and access restrictions from authorized model state.
/// Unknown parts, duplicate names and ambiguous clear controls are rejected.
pub fn bind_media_parts<'a>(
    parts: &'a MediaParts,
    definitions: &[MediaField<'a>],
    scalar: &[&str],
    media: &[&str],
) -> Result<(crate::FormValues, Vec<MediaField<'a>>), FormErrors> {
    let mut errors = FormErrors::default();
    let mut seen = std::collections::BTreeSet::new();
    let mut values = crate::FormValues::default();
    for name in media {
        let clear = format!("{name}__clear");
        if scalar.contains(name)
            || scalar.contains(&clear.as_str())
            || media.contains(&clear.as_str())
            || *name == "csrf_token"
        {
            errors.push(*name, "validation.duplicate");
        }
    }
    for (name, value) in &parts.text {
        if !seen.insert(name.as_str()) {
            errors.push(name, "validation.duplicate");
        } else if scalar.contains(&name.as_str()) || name == "csrf_token" {
            values.insert(name, value);
        } else if name
            .strip_suffix("__clear")
            .is_some_and(|field| media.contains(&field))
        {
            if !matches!(value.as_str(), "1" | "true") {
                errors.push(name, "validation.upload");
            }
        } else {
            errors.push(name, "validation.readonly");
        }
    }
    for file in &parts.files {
        if !seen.insert(file.field.as_str()) {
            errors.push(&file.field, "validation.duplicate");
        } else if !media.contains(&file.field.as_str()) {
            errors.push(&file.field, "validation.readonly");
        }
    }
    let mut fields = Vec::new();
    for definition in definitions {
        if !media.contains(&definition.name) || definition.incoming.is_some() || definition.clear {
            errors.push(definition.name, "validation.upload");
            continue;
        }
        let clear = parts.cleared(definition.name);
        let file = parts.file(definition.name);
        if clear && (file.is_some() || definition.existing.is_none()) {
            errors.push(definition.name, "validation.upload");
        }
        fields.push(MediaField {
            name: definition.name,
            kind: definition.kind,
            required: definition.required,
            readonly: definition.readonly,
            existing: definition.existing,
            clear,
            limits: definition.limits,
            incoming: file.map(|file| IncomingFile {
                original_name: &file.original_name,
                declared_type: file.declared_type.as_deref(),
                bytes: &file.bytes,
            }),
        });
    }
    for name in media {
        if definitions
            .iter()
            .filter(|field| field.name == *name)
            .count()
            != 1
        {
            errors.push(*name, "validation.upload");
        }
    }
    if !errors.is_empty() {
        return Err(errors);
    }
    Ok((values, fields))
}

fn multipart_error(error: MultipartError) -> FormErrors {
    let mut errors = FormErrors::default();
    match error {
        MultipartError::TooLarge => errors.push_form("validation.upload_size"),
        MultipartError::DuplicateField(name) => errors.push(name, "validation.duplicate"),
        MultipartError::InvalidFilename(_) => errors.push_form("validation.upload_name"),
        MultipartError::Malformed => errors.push_form("validation.upload"),
    }
    errors
}

/// HTML for one media field. The current name is escaped and is not a path.
pub struct MediaView<'a> {
    pub name: &'a str,
    pub label: &'a str,
    pub image: bool,
    pub required: bool,
    pub readonly: bool,
    pub current_name: Option<&'a str>,
    pub error: Option<&'a str>,
}

pub fn render_media_field(view: MediaView<'_>) -> String {
    let name = escape(view.name);
    let label = escape(view.label);
    let mut html = format!("<label for=\"{name}\">{label}</label>");
    if let Some(current) = view.current_name {
        html.push_str(&format!("<p>{}</p>", escape(current)));
    }
    if !view.readonly {
        let accept = if view.image {
            " accept=\"image/png,image/jpeg\""
        } else {
            ""
        };
        let required = if view.required && view.current_name.is_none() {
            " required"
        } else {
            ""
        };
        html.push_str(&format!(
            "<input id=\"{name}\" name=\"{name}\" type=\"file\"{accept}{required}>"
        ));
        if view.current_name.is_some() && !view.required {
            html.push_str(&format!(
                "<input type=\"checkbox\" name=\"{name}__clear\" value=\"1\">"
            ));
        }
    }
    if let Some(error) = view.error {
        html.push_str(&format!("<p role=\"alert\">{}</p>", escape(error)));
    }
    html
}

/// Database save failed after staging. The staged ids were deleted when `abort` succeeded.
#[derive(Debug)]
pub enum MediaFinishError<E> {
    Stage(StorageError),
    Database { error: E, abort: AbortReport },
}

/// Stages, then polls `save`, then commits or aborts storage.
///
/// `save` must be lazy. Its work starts when this function polls it, after
/// staging has succeeded. A storage `commit` still cannot undo `save`.
pub async fn finish_media<S, T, E, F>(
    plan: UploadPlan,
    storage: &S,
    now: i64,
    ttl: i64,
    save: F,
) -> Result<(T, CommitReport), MediaFinishError<E>>
where
    S: Storage + ?Sized,
    F: Future<Output = Result<T, E>>,
{
    let staged = match plan.stage(storage, now, ttl).await {
        Ok(staged) => staged,
        Err(error) => return Err(MediaFinishError::Stage(error)),
    };
    match save.await {
        Ok(value) => Ok((value, staged.commit(storage).await)),
        Err(error) => Err(MediaFinishError::Database {
            error,
            abort: staged.abort(storage).await,
        }),
    }
}

/// Reserved form save failures preserve candidate IDs for explicit recovery.
#[derive(Debug)]
pub enum ReservedMediaFinishError<E> {
    Stage(fexu_storage::ReservedStageError),
    Save(fexu_storage::ReferencedSaveError<E>),
}

/// Stage a validated form plan and commit its model and ledger changes together.
///
/// The callback must authorize the actual model row and compare or lock its
/// current fields against `previous` before writing `bound`, using only the
/// supplied transaction without committing it. All writers must cooperate.
/// Use the original storage namespace and an initialized ledger. Cleanup
/// policy requires separately authorized deletion and settled external writes.
/// Failure never authorizes deletion of the reported candidates.
pub async fn finish_reserved_media<S, T, E, F>(
    plan: UploadPlan,
    storage: &S,
    ledger: &fexu_storage::ReferenceLedger,
    now: i64,
    ttl: i64,
    policy: fexu_storage::DetachedMediaPolicy,
    save: F,
) -> Result<(T, fexu_storage::ReferencedCommitReport), ReservedMediaFinishError<E>>
where
    S: Storage + ?Sized,
    F: AsyncFnOnce(
        &fexu_db::driver::DatabaseTransaction,
        &[fexu_storage::BoundMedia],
        &[fexu_storage::BoundMedia],
    ) -> Result<T, E>,
{
    let staged = plan
        .stage_referenced(storage, ledger, now, ttl)
        .await
        .map_err(ReservedMediaFinishError::Stage)?;
    staged
        .commit_with_policy(storage, policy, save)
        .await
        .map_err(ReservedMediaFinishError::Save)
}

/// Create a generated model inside a reserved media save transaction.
///
/// A new row cannot have previous media references. The caller must authorize
/// creation and the owner, and build a DTO using only authorized fields.
/// Project the actual created row's complete media field set, not form input.
/// A mismatch must abort the outer transaction. This helper does not commit.
pub async fn create_media_model<M, P, F>(
    tx: &fexu_db::driver::DatabaseTransaction,
    previous: &[fexu_storage::BoundMedia],
    bound: &[fexu_storage::BoundMedia],
    project: P,
    payload: F,
) -> Result<M, fexu_core::FexuError>
where
    M: fexu_db::ModelRepository,
    P: Fn(&M) -> Vec<fexu_storage::BoundMedia>,
    F: FnOnce(&[fexu_storage::BoundMedia]) -> Result<M::Create, fexu_core::FexuError>,
{
    use fexu_core::FexuError;

    if previous.iter().any(|field| field.media.is_some()) {
        return Err(FexuError::Validation("new model has previous media".into()));
    }
    let input = payload(bound)?;
    let created = M::create_tx(tx, input).await?;
    if !same_media_bindings(&project(&created), bound) {
        return Err(FexuError::Validation("incorrect media bindings".into()));
    }
    Ok(created)
}

/// Update a generated model inside a reserved media save transaction.
///
/// The scope must come from the caller's authorization policy. The projection
/// must return the actual media bindings of the row for every field in the
/// plan, including absent values. It must not depend on submitted input.
/// The payload builder must write the proposed bindings and only authorized
/// fields. The returned model is checked against the proposed bindings.
/// Every other reference writer must follow the same ledger protocol.
pub async fn update_media_model<M, P, F>(
    tx: &fexu_db::driver::DatabaseTransaction,
    id: Uuid,
    scope: &fexu_core::QueryScope,
    previous: &[fexu_storage::BoundMedia],
    bound: &[fexu_storage::BoundMedia],
    project: P,
    payload: F,
) -> Result<M, fexu_core::FexuError>
where
    M: fexu_db::ModelRepository,
    P: Fn(&M) -> Vec<fexu_storage::BoundMedia>,
    F: FnOnce(&M, &[fexu_storage::BoundMedia]) -> Result<M::Update, fexu_core::FexuError>,
{
    use fexu_core::FexuError;
    use fexu_db::{col, ModelQuery};

    let locked = M::query()
        .filter(col("id").eq(id))
        .scope(scope.clone())
        .lock_existing(tx)
        .await?;
    if locked.rows != 1 {
        return Err(FexuError::NotFound);
    }
    let current = M::get_tx(tx, id, scope).await?.ok_or(FexuError::NotFound)?;
    if !same_media_bindings(&project(&current), previous) {
        return Err(FexuError::Validation("stale media bindings".into()));
    }
    let update = payload(&current, bound)?;
    let updated = M::update_tx(tx, id, update, scope).await?;
    if !same_media_bindings(&project(&updated), bound) {
        return Err(FexuError::Validation("incorrect media bindings".into()));
    }
    Ok(updated)
}

/// Delete an existing scoped model and detach its media in the supplied transaction.
///
/// The caller must authorize deletion, project every actual media field and
/// propagate any error to roll back the entire transaction. Cascade-deleted
/// rows with media references require separate coordination. Cleanup requires
/// authorization for permanent deletion and settled external writes.
/// No storage I/O or independent commit occurs here.
pub async fn delete_media_model<M, P>(
    tx: &fexu_db::driver::DatabaseTransaction,
    id: Uuid,
    scope: &fexu_core::QueryScope,
    previous: &[fexu_storage::BoundMedia],
    project: P,
    policy: fexu_storage::DetachedMediaPolicy,
) -> Result<Vec<MediaRef>, fexu_core::FexuError>
where
    M: fexu_db::ModelRepository,
    P: Fn(&M) -> Vec<fexu_storage::BoundMedia>,
{
    use fexu_core::FexuError;
    use fexu_db::{col, DeleteOutcome, ModelQuery};
    use fexu_storage::{DetachedMediaPolicy, ReferenceLedger};

    let locked = M::query()
        .filter(col("id").eq(id))
        .scope(scope.clone())
        .lock_existing(tx)
        .await?;
    if locked.rows != 1 {
        return Err(FexuError::NotFound);
    }
    let current = M::get_tx(tx, id, scope).await?.ok_or(FexuError::NotFound)?;
    if !same_media_bindings(&project(&current), previous) {
        return Err(FexuError::Validation("stale media bindings".into()));
    }
    if !matches!(M::delete_tx(tx, id, scope).await?, DeleteOutcome::Deleted) {
        return Err(FexuError::NotFound);
    }
    let mut detached: Vec<_> = previous.iter().filter_map(|field| field.media).collect();
    detached.sort_by_key(|media| (media.owner, media.id));
    for media in &detached {
        ReferenceLedger::detach(tx, *media)
            .await
            .map_err(|_| FexuError::Validation("media detach failed".into()))?;
    }
    if policy == DetachedMediaPolicy::Cleanup {
        for media in &detached {
            ReferenceLedger::admit_detached_cleanup(tx, *media)
                .await
                .map_err(|_| FexuError::Validation("media cleanup admission failed".into()))?;
        }
    }
    Ok(detached)
}

// Exact field sets, independent of order; reject duplicate projections.
fn same_media_bindings(
    actual: &[fexu_storage::BoundMedia],
    expected: &[fexu_storage::BoundMedia],
) -> bool {
    actual.len() == expected.len()
        && expected.iter().all(|field| {
            let mut matches = actual.iter().filter(|item| item.field == field.field);
            matches.next().is_some_and(|item| item.media == field.media) && matches.next().is_none()
        })
        && expected.iter().enumerate().all(|(index, field)| {
            !expected[..index]
                .iter()
                .any(|item| item.field == field.field)
        })
}

#[cfg(test)]
mod tests {
    use super::{
        bind_media, finish_media, read_media_parts, render_media_field, MediaField, MediaView,
    };
    use fexu_storage::{ImageLimits, LocalStorage, MediaPolicy, MediaRef, OwnerAccess, Storage};
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::Arc;
    use uuid::Uuid;

    fn policy() -> MediaPolicy {
        MediaPolicy {
            max_bytes: 64_000,
            max_request_bytes: 80_000,
            file_types: &["text/plain"],
            image_limits: ImageLimits {
                max_bytes: 64_000,
                max_width: 8,
                max_height: 8,
                max_pixels: 64,
            },
        }
    }

    fn tight() -> ImageLimits {
        ImageLimits {
            max_bytes: 32,
            max_width: 1,
            max_height: 1,
            max_pixels: 1,
        }
    }

    #[test]
    fn field_errors_cover_name_type_owner_and_readonly() {
        let owner = Uuid::new_v4();
        let other = Uuid::new_v4();
        let foreign = bind_media(
            other,
            owner,
            &OwnerAccess,
            &policy(),
            &[MediaField::file("notes")
                .required()
                .upload("notes.txt", None, b"hello")],
        );
        assert_eq!(
            foreign.unwrap_err().for_field("notes"),
            Some("validation.upload")
        );
        let names = [
            ("../notes.txt", "validation.upload_name"),
            ("<script>.txt", "validation.upload_name"),
            ("café.txt", "validation.upload_name"),
            ("notes.txt", "validation.upload_type"),
        ];
        for (name, code) in names {
            let bytes: &[u8] =
                if name.ends_with(".txt") && !name.contains('<') && !name.contains('/') {
                    b"\x89PNG"
                } else {
                    b"hello"
                };
            let errors = bind_media(
                owner,
                owner,
                &OwnerAccess,
                &policy(),
                &[MediaField::file("notes")
                    .required()
                    .upload(name, Some("text/plain"), bytes)],
            )
            .unwrap_err();
            assert_eq!(errors.for_field("notes"), Some(code), "{name}");
        }
        let readonly = bind_media(
            owner,
            owner,
            &OwnerAccess,
            &policy(),
            &[MediaField::file("notes")
                .readonly()
                .existing(MediaRef {
                    owner,
                    id: Uuid::new_v4(),
                })
                .upload("notes.txt", None, b"hello")],
        )
        .unwrap_err();
        assert_eq!(readonly.for_field("notes"), Some("validation.readonly"));
        let truncated = bind_media(
            owner,
            owner,
            &OwnerAccess,
            &policy(),
            &[MediaField::image("photo")
                .required()
                .limits(tight())
                .upload("photo.png", Some("image/png"), b"\x89PNG\r\n\x1a\ncut")],
        )
        .unwrap_err();
        assert_eq!(truncated.for_field("photo"), Some("validation.upload_type"));
    }

    #[test]
    fn multipart_rejects_duplicates_and_a_forged_type_stays_unbound() {
        let body = b"\
--bound\r\nContent-Disposition: form-data; name=\"notes\"; filename=\"notes.txt\"\r\nContent-Type: text/plain\r\n\r\nhello\r\n\
--bound\r\nContent-Disposition: form-data; name=\"notes\"; filename=\"other.txt\"\r\n\r\nagain\r\n\
--bound--\r\n";
        let duplicate = read_media_parts("multipart/form-data; boundary=bound", body, 8_000);
        assert_eq!(
            duplicate.unwrap_err().for_field("notes"),
            Some("validation.duplicate")
        );
        let once = b"\
--bound\r\nContent-Disposition: form-data; name=\"notes\"; filename=\"../notes.txt\"\r\nContent-Type: text/plain\r\n\r\nhello\r\n\
--bound\r\nContent-Disposition: form-data; name=\"notes__clear\"\r\n\r\n1\r\n\
--bound--\r\n";
        assert_eq!(
            read_media_parts("multipart/form-data; boundary=bound", once, 8_000)
                .unwrap_err()
                .form_error(),
            Some("validation.upload_name")
        );
        let html = render_media_field(MediaView {
            name: "notes",
            label: "Notes",
            image: false,
            required: false,
            readonly: false,
            current_name: Some("<script>"),
            error: Some("invalid"),
        });
        assert!(html.contains("&lt;script&gt;"));
        assert!(!html.contains("<script>"));
        assert!(html.contains("name=\"notes__clear\""));
    }

    #[tokio::test]
    async fn a_failed_database_save_keeps_the_previous_file() {
        let directory = std::env::temp_dir().join(format!("fexu-form-media-{}", Uuid::new_v4()));
        let storage = LocalStorage::open(&directory, 64_000, &["text/plain"]).unwrap();
        let owner = Uuid::new_v4();
        let previous = storage.save(owner, "notes.txt", b"hello").await.unwrap();
        let plan = bind_media(
            owner,
            owner,
            &OwnerAccess,
            &policy(),
            &[MediaField::file("notes")
                .required()
                .existing(MediaRef {
                    owner,
                    id: previous.id,
                })
                .upload("notes.txt", Some("text/plain"), b"updated")],
        )
        .unwrap();
        let started = Arc::new(AtomicBool::new(false));
        let flag = started.clone();
        let failed = finish_media(plan, &storage, 1_000, 60, async move {
            flag.store(true, Ordering::SeqCst);
            Err::<(), &str>("rolled back")
        })
        .await;
        assert!(started.load(Ordering::SeqCst));
        assert!(failed.is_err());
        let (_, bytes) = storage.read(owner, previous.id).await.unwrap();
        assert_eq!(bytes, b"hello");
        let kept = std::fs::read_dir(directory.join(owner.to_string()))
            .unwrap()
            .filter_map(|entry| entry.ok())
            .filter(|entry| {
                entry
                    .file_name()
                    .to_str()
                    .is_some_and(|name| Uuid::parse_str(name).is_ok())
            })
            .count();
        assert_eq!(kept, 1);
        let _ = std::fs::remove_dir_all(directory);
    }

    #[tokio::test]
    async fn stage_failure_does_not_run_the_database_save() {
        let directory = std::env::temp_dir().join(format!("fexu-form-stage-{}", Uuid::new_v4()));
        let storage = LocalStorage::open(&directory, 4, &["text/plain"]).unwrap();
        let owner = Uuid::new_v4();
        let plan = bind_media(
            owner,
            owner,
            &OwnerAccess,
            &policy(),
            &[MediaField::file("notes")
                .required()
                .upload("notes.txt", None, b"hello")],
        )
        .unwrap();
        let started = Arc::new(AtomicBool::new(false));
        let flag = started.clone();
        let failed = finish_media(plan, &storage, 1_000, 60, async move {
            flag.store(true, Ordering::SeqCst);
            Ok::<(), ()>(())
        })
        .await;
        assert!(failed.is_err());
        assert!(!started.load(Ordering::SeqCst));
        let _ = std::fs::remove_dir_all(directory);
    }

    async fn reserved_form_contract(url: &str) {
        use super::{finish_reserved_media, ReservedMediaFinishError};
        use fexu_db::driver::{ConnectionTrait, Statement, Value};
        use fexu_storage::{
            DetachedMediaPolicy, ReferenceLedger, ReferencedSaveFailure, UploadState,
        };
        use std::time::{SystemTime, UNIX_EPOCH};

        let directory = std::env::temp_dir().join(format!("fexu-form-reserved-{}", Uuid::new_v4()));
        let storage = LocalStorage::open(&directory, 64_000, &["text/plain"]).unwrap();
        let db = fexu_db::connect(url).await.unwrap();
        let backend = db.get_database_backend();
        let ledger = ReferenceLedger::new(db.clone());
        ledger.initialize().await.unwrap();
        db.execute_unprepared("CREATE TABLE media_form (id TEXT PRIMARY KEY NOT NULL)")
            .await
            .unwrap();
        let owner = Uuid::new_v4();
        ledger.configure_owner_quota(owner, 2, 8).await.unwrap();
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_secs() as i64;
        let plan = || {
            bind_media(
                owner,
                owner,
                &OwnerAccess,
                &policy(),
                &[MediaField::file("notes").upload("note.txt", None, b"data")],
            )
            .unwrap()
        };
        let failed = finish_reserved_media(
            plan(),
            &storage,
            &ledger,
            now,
            600,
            DetachedMediaPolicy::Retain,
            async |tx, previous, bound| {
                assert_eq!(previous[0].media, None);
                assert!(bound[0].media.is_some());
                tx.execute_unprepared("INSERT INTO media_form VALUES ('rollback')")
                    .await
                    .unwrap();
                Err::<(), _>("stale")
            },
        )
        .await
        .unwrap_err();
        let ReservedMediaFinishError::Save(error) = failed else {
            panic!("expected model failure");
        };
        assert!(matches!(
            error.failure,
            ReferencedSaveFailure::Model("stale")
        ));
        assert_eq!(error.candidates.len(), 1);
        let candidate = error.candidates[0];
        assert_eq!(
            ledger.upload_state(candidate).await.unwrap(),
            Some(UploadState::Staged)
        );
        assert_eq!(storage.read(owner, candidate.id).await.unwrap().1, b"data");
        let ((), report) = finish_reserved_media(
            plan(),
            &storage,
            &ledger,
            now,
            600,
            DetachedMediaPolicy::Retain,
            async |tx, previous, bound| {
                assert_eq!(previous[0].media, None);
                let media = bound[0].media.unwrap();
                let sql = match backend {
                    fexu_db::driver::DatabaseBackend::Sqlite => "INSERT INTO media_form VALUES (?)",
                    fexu_db::driver::DatabaseBackend::Postgres => {
                        "INSERT INTO media_form VALUES ($1)"
                    }
                    _ => unreachable!(),
                };
                tx.execute(Statement::from_sql_and_values(
                    backend,
                    sql,
                    [Value::from(media.id.to_string())],
                ))
                .await
                .unwrap();
                Ok::<(), ()>(())
            },
        )
        .await
        .unwrap();
        let media = report.bound[0].media.unwrap();
        assert_eq!(
            ledger.upload_state(media).await.unwrap(),
            Some(UploadState::Committed)
        );
        let rows = db
            .query_all(Statement::from_string(backend, "SELECT id FROM media_form"))
            .await
            .unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(
            rows[0].try_get::<String>("", "id").unwrap(),
            media.id.to_string()
        );
        assert_eq!(
            storage.metadata(owner, media.id).await.unwrap().expires_at,
            None
        );
        let denied = finish_reserved_media(
            plan(),
            &storage,
            &ledger,
            now,
            600,
            DetachedMediaPolicy::Retain,
            async |_, _, _| -> Result<(), ()> { panic!("quota denial reached model callback") },
        )
        .await
        .unwrap_err();
        assert!(matches!(
            denied,
            ReservedMediaFinishError::Stage(error)
                if error.error == fexu_storage::StorageError::QuotaExceeded
        ));
        let audit = ledger.audit_owner_quota(owner).await.unwrap().unwrap();
        assert!(audit.counters_match_journal());
        assert_eq!(audit.quota.reserved_files, 2);
        assert_eq!(audit.quota.reserved_bytes, 8);
        drop(ledger);
        db.close().await.unwrap();
        std::fs::remove_dir_all(directory).unwrap();
    }

    #[tokio::test]
    async fn sqlite_reserved_media_form_contract() {
        reserved_form_contract("sqlite::memory:").await;
    }

    #[tokio::test]
    #[ignore = "requires disposable PostgreSQL"]
    async fn postgres_reserved_media_form_contract() {
        let url = std::env::var("DATABASE_URL").unwrap();
        let fixture = fexu_db::DisposablePostgres::create(&url).await.unwrap();
        reserved_form_contract(fixture.url()).await;
        fixture.drop_database().await.unwrap();
    }

    #[tokio::test]
    async fn sqlite_rollback_and_commit_follow_the_storage_contract() {
        roundtrip("sqlite::memory:", fexu_db::driver::DatabaseBackend::Sqlite).await;
    }

    #[tokio::test]
    #[ignore = "requires DATABASE_URL for a disposable PostgreSQL database"]
    async fn postgres_media_form_abort_follows_the_database() {
        let url = std::env::var("DATABASE_URL").unwrap_or_default();
        assert!(
            url.starts_with("postgres"),
            "DATABASE_URL must be PostgreSQL"
        );
        roundtrip(&url, fexu_db::driver::DatabaseBackend::Postgres).await;
    }

    async fn roundtrip(url: &str, backend: fexu_db::driver::DatabaseBackend) {
        use fexu_db::driver::{ConnectionTrait, TransactionTrait};
        let directory = std::env::temp_dir().join(format!("fexu-form-db-{}", Uuid::new_v4()));
        let storage = LocalStorage::open(&directory, 64_000, &["text/plain"]).unwrap();
        let owner = Uuid::new_v4();
        let previous = storage.save(owner, "notes.txt", b"hello").await.unwrap();
        let plan = bind_media(
            owner,
            owner,
            &OwnerAccess,
            &policy(),
            &[MediaField::file("notes")
                .existing(MediaRef {
                    owner,
                    id: previous.id,
                })
                .upload("notes.txt", None, b"updated")],
        )
        .unwrap();
        let db = fexu_db::connect(url).await.expect("database");
        db.execute(fexu_db::driver::Statement::from_string(
            backend,
            "DROP TABLE IF EXISTS fexu_form_media",
        ))
        .await
        .unwrap();
        db.execute(fexu_db::driver::Statement::from_string(
            backend,
            "CREATE TABLE fexu_form_media (id TEXT PRIMARY KEY NOT NULL)",
        ))
        .await
        .unwrap();
        let failed = finish_media(plan, &storage, 1_000, 60, async {
            let tx = db.begin().await.unwrap();
            tx.execute(fexu_db::driver::Statement::from_string(
                backend,
                "INSERT INTO fexu_form_media (id) VALUES ('new')",
            ))
            .await
            .unwrap();
            tx.rollback().await.unwrap();
            Err::<(), &str>("rolled back")
        })
        .await;
        assert!(failed.is_err());
        assert!(storage.read(owner, previous.id).await.is_ok());
        let rows = db
            .query_all(fexu_db::driver::Statement::from_string(
                backend,
                "SELECT id FROM fexu_form_media",
            ))
            .await
            .unwrap();
        assert!(rows.is_empty());
        let plan = bind_media(
            owner,
            owner,
            &OwnerAccess,
            &policy(),
            &[MediaField::file("notes")
                .existing(MediaRef {
                    owner,
                    id: previous.id,
                })
                .upload("notes.txt", None, b"stored")],
        )
        .unwrap();
        let ((), report) = finish_media(plan, &storage, 1_000, 60, async {
            let tx = db.begin().await.unwrap();
            tx.execute(fexu_db::driver::Statement::from_string(
                backend,
                "INSERT INTO fexu_form_media (id) VALUES ('kept')",
            ))
            .await
            .unwrap();
            tx.commit().await.unwrap();
            Ok::<(), &str>(())
        })
        .await
        .expect("commit");
        assert!(report.removal_failed.is_empty());
        assert!(storage.read(owner, previous.id).await.is_err());
        let bound = report
            .bound
            .iter()
            .find(|item| item.field == "notes")
            .and_then(|item| item.media)
            .expect("bound");
        let (_, bytes) = storage.read(owner, bound.id).await.unwrap();
        assert_eq!(bytes, b"stored");
        db.execute(fexu_db::driver::Statement::from_string(
            backend,
            "DROP TABLE IF EXISTS fexu_form_media",
        ))
        .await
        .unwrap();
        let _ = std::fs::remove_dir_all(directory);
    }
}
