//! Opt-in reserved media writes for custom admin handlers.

use crate::{audit, http, registry::redact, AdminRegistry};
use fexu_auth::{AppState, AuthUser};
use fexu_core::FexuError;
use fexu_db::driver::TransactionTrait;
use fexu_db::DeleteOutcome;
use fexu_forms::{finish_reserved_media, ReservedMediaFinishError};
use fexu_storage::{
    BoundMedia, DetachedMediaPolicy, MediaRef, PlannedField, ReferenceLedger,
    ReferencedCommitReport, Storage, UploadPlan,
};
use serde_json::{Map, Value};
use uuid::Uuid;

#[derive(Debug)]
pub enum AdminMediaError {
    Access(FexuError),
    Save(ReservedMediaFinishError<FexuError>),
}

/// Update a registered admin model with a validated reserved media plan.
///
/// The caller must authenticate the session and verify CSRF before calling.
/// The ledger must use the same database as state and the original storage
/// namespace. Project actual complete row bindings, including absent fields.
/// Configured media fields must exactly match the plan before staging.
/// Stored UUIDs must also match the previous and proposed bindings.
/// If configured, the row owner must match every present media binding.
/// The payload builder must write the proposed bindings and only authorized
/// fields. All other writers must cooperate; built-in routes are unchanged.
/// Cleanup requires independently authorized deletion and settled writes.
#[allow(clippy::too_many_arguments)]
pub async fn update_reserved_admin_media<S, P, F>(
    state: &AppState,
    registry: &AdminRegistry,
    user: &AuthUser,
    model_key: &str,
    id: Uuid,
    plan: UploadPlan,
    storage: &S,
    ledger: &ReferenceLedger,
    now: i64,
    ttl: i64,
    policy: DetachedMediaPolicy,
    project: P,
    payload: F,
) -> Result<(Value, ReferencedCommitReport), AdminMediaError>
where
    S: Storage + ?Sized,
    P: Fn(&Value) -> Vec<BoundMedia>,
    F: FnOnce(&Value, &[BoundMedia]) -> Result<Map<String, Value>, FexuError>,
{
    if !user.is_active || !user.is_staff || !registry.sealed() {
        return Err(AdminMediaError::Access(FexuError::Forbidden));
    }
    let model = registry
        .find(model_key)
        .ok_or(AdminMediaError::Access(FexuError::NotFound))?;
    http::reserved_gate(state, registry, user, model.as_ref(), "update")
        .await
        .map_err(AdminMediaError::Access)?;
    let scope = http::access_scope(model.as_ref(), user, true);
    check_declared_plan(registry, model_key, &plan).map_err(AdminMediaError::Access)?;
    finish_reserved_media(
        plan,
        storage,
        ledger,
        now,
        ttl,
        policy,
        async |tx, previous, bound| {
            model.lock_in(tx, id, &scope).await?;
            let current = model
                .read_in(tx, id, &scope)
                .await?
                .ok_or(FexuError::NotFound)?;
            if model.policy_bound()
                && !user.is_superuser
                && !model.object_allows(user, "update", &current)
            {
                return Err(FexuError::NotFound);
            }
            if !same_bindings(&project(&current), previous)
                || !stored_bindings_match(registry, model_key, &current, previous)
            {
                return Err(FexuError::Validation("stale media bindings".into()));
            }
            let body = payload(&current, bound)?;
            let fields = registry.field_slice(model.meta());
            http::reject_locked(fields, &body, false).map_err(FexuError::Validation)?;
            if body.keys().any(|key| {
                !fields
                    .iter()
                    .any(|field| field.name == key && !audit::concealed(field))
                    || !model
                        .field_contracts()
                        .iter()
                        .any(|contract| contract.column == key && contract.in_update)
            }) {
                return Err(FexuError::Forbidden);
            }
            let mut updated = model
                .update_in(tx, id, Value::Object(body), &scope, user)
                .await?;
            if !same_bindings(&project(&updated), bound)
                || !stored_bindings_match(registry, model_key, &updated, bound)
            {
                return Err(FexuError::Validation("incorrect media bindings".into()));
            }
            audit::insert(
                tx,
                &audit::Event {
                    actor_id: user.id,
                    model_key: model_key.to_owned(),
                    record_id: id.to_string(),
                    action: "update".into(),
                    outcome: "ok".into(),
                    summary: audit::change_summary(model.meta(), Some(&current), Some(&updated)),
                    operation_id: None,
                },
            )
            .await?;
            redact(model.meta(), &mut updated);
            Ok(updated)
        },
    )
    .await
    .map_err(AdminMediaError::Save)
}

/// Create an admin record with reserved uploads and a transactional audit entry.
///
/// The same authentication, CSRF, namespace and cooperative writer obligations
/// as in [`update_reserved_admin_media`] apply. No previous media may be present.
#[allow(clippy::too_many_arguments)]
pub async fn create_reserved_admin_media<S, P, F>(
    state: &AppState,
    registry: &AdminRegistry,
    user: &AuthUser,
    model_key: &str,
    plan: UploadPlan,
    storage: &S,
    ledger: &ReferenceLedger,
    now: i64,
    ttl: i64,
    project: P,
    payload: F,
) -> Result<(Value, ReferencedCommitReport), AdminMediaError>
where
    S: Storage + ?Sized,
    P: Fn(&Value) -> Vec<BoundMedia>,
    F: FnOnce(&[BoundMedia]) -> Result<Map<String, Value>, FexuError>,
{
    if !user.is_active || !user.is_staff || !registry.sealed() {
        return Err(AdminMediaError::Access(FexuError::Forbidden));
    }
    let model = registry
        .find(model_key)
        .ok_or(AdminMediaError::Access(FexuError::NotFound))?;
    http::reserved_gate(state, registry, user, model.as_ref(), "create")
        .await
        .map_err(AdminMediaError::Access)?;
    check_declared_plan(registry, model_key, &plan).map_err(AdminMediaError::Access)?;
    finish_reserved_media(
        plan,
        storage,
        ledger,
        now,
        ttl,
        DetachedMediaPolicy::Retain,
        async |tx, previous, bound| {
            if previous.iter().any(|field| field.media.is_some()) {
                return Err(FexuError::Validation("create has previous media".into()));
            }
            let body = payload(bound)?;
            let fields = registry.field_slice(model.meta());
            http::reject_locked(fields, &body, true).map_err(FexuError::Validation)?;
            if body.keys().any(|key| {
                !fields
                    .iter()
                    .any(|field| field.name == key && !audit::concealed(field))
                    || !model
                        .field_contracts()
                        .iter()
                        .any(|contract| contract.column == key && contract.in_create)
            }) {
                return Err(FexuError::Forbidden);
            }
            let mut created = model.create_in(tx, Value::Object(body), user).await?;
            if !same_bindings(&project(&created), bound)
                || !stored_bindings_match(registry, model_key, &created, bound)
            {
                return Err(FexuError::Validation("incorrect media bindings".into()));
            }
            let id = created
                .get("id")
                .and_then(Value::as_str)
                .and_then(|value| Uuid::parse_str(value).ok())
                .ok_or_else(|| FexuError::Validation("missing record id".into()))?;
            audit::insert(
                tx,
                &audit::Event {
                    actor_id: user.id,
                    model_key: model_key.to_owned(),
                    record_id: id.to_string(),
                    action: "create".into(),
                    outcome: "ok".into(),
                    summary: audit::change_summary(model.meta(), None, Some(&created)),
                    operation_id: None,
                },
            )
            .await?;
            redact(model.meta(), &mut created);
            Ok(created)
        },
    )
    .await
    .map_err(AdminMediaError::Save)
}

/// Delete a scoped admin record, detach its enrolled references and write audit.
///
/// Caller authentication, CSRF and cooperative writer obligations still apply.
/// Supply the complete previous projection from authorized state. Cascading
/// deletes and other dependent records require separate coordination. Cleanup
/// admits only detached references; this function never deletes physical bytes.
#[allow(clippy::too_many_arguments)]
pub async fn delete_reserved_admin_media<P>(
    state: &AppState,
    registry: &AdminRegistry,
    user: &AuthUser,
    model_key: &str,
    id: Uuid,
    previous: &[BoundMedia],
    project: P,
    policy: DetachedMediaPolicy,
) -> Result<Vec<MediaRef>, FexuError>
where
    P: Fn(&Value) -> Vec<BoundMedia>,
{
    if !user.is_active || !user.is_staff || !registry.sealed() {
        return Err(FexuError::Forbidden);
    }
    let model = registry.find(model_key).ok_or(FexuError::NotFound)?;
    http::reserved_gate(state, registry, user, model.as_ref(), "delete").await?;
    check_declared_fields(
        registry.reserved_media_fields(model_key),
        previous.iter().map(|field| field.field.as_str()),
    )?;
    let scope = http::access_scope(model.as_ref(), user, true);
    let tx = state.db.begin().await.map_err(FexuError::database)?;
    let result = async {
        model.lock_in(&tx, id, &scope).await?;
        let current = model
            .read_in(&tx, id, &scope)
            .await?
            .ok_or(FexuError::NotFound)?;
        if model.policy_bound()
            && !user.is_superuser
            && !model.object_allows(user, "delete", &current)
        {
            return Err(FexuError::NotFound);
        }
        if !same_bindings(&project(&current), previous)
            || !stored_bindings_match(registry, model_key, &current, previous)
        {
            return Err(FexuError::Validation("stale media bindings".into()));
        }
        if model.delete_in(&tx, id, &scope, user).await? != DeleteOutcome::Deleted {
            return Err(FexuError::NotFound);
        }
        let mut detached: Vec<_> = previous.iter().filter_map(|field| field.media).collect();
        detached.sort_by_key(|media| (media.owner, media.id));
        for media in &detached {
            ReferenceLedger::detach(&tx, *media)
                .await
                .map_err(|_| FexuError::Validation("media detach failed".into()))?;
        }
        if policy == DetachedMediaPolicy::Cleanup {
            for media in &detached {
                ReferenceLedger::admit_detached_cleanup(&tx, *media)
                    .await
                    .map_err(|_| FexuError::Validation("media cleanup admission failed".into()))?;
            }
        }
        audit::insert(
            &tx,
            &audit::Event {
                actor_id: user.id,
                model_key: model_key.to_owned(),
                record_id: id.to_string(),
                action: "delete".into(),
                outcome: "ok".into(),
                summary: audit::change_summary(model.meta(), Some(&current), None),
                operation_id: None,
            },
        )
        .await?;
        Ok(detached)
    }
    .await;
    fexu_db::conclude(tx, result, FexuError::database).await
}

// Preserve the original explicit adapter contract for models without a declaration.
fn check_declared_fields<'a>(
    declared: &[&str],
    supplied: impl Iterator<Item = &'a str>,
) -> Result<(), FexuError> {
    if declared.is_empty() {
        return Ok(());
    }
    let supplied: Vec<_> = supplied.collect();
    let complete = declared.iter().all(|name| supplied.contains(name));
    if supplied.len() != declared.len() || !complete {
        return Err(FexuError::Validation(
            "media fields do not match the admin declaration".into(),
        ));
    }
    Ok(())
}

fn check_declared_plan(
    registry: &AdminRegistry,
    model_key: &str,
    plan: &UploadPlan,
) -> Result<(), FexuError> {
    check_declared_fields(
        registry.reserved_media_fields(model_key),
        plan.fields().map(|decision| match decision {
            PlannedField::Absent { field }
            | PlannedField::Keep { field, .. }
            | PlannedField::Remove { field, .. }
            | PlannedField::Stage { field, .. } => field,
        }),
    )
}

// A configured UUID column must agree with the proposed or previous binding.
// A configured owner column must agree with each present media binding.
fn stored_bindings_match(
    registry: &AdminRegistry,
    model_key: &str,
    row: &Value,
    bindings: &[BoundMedia],
) -> bool {
    if let Some(column) = registry.reserved_media_owner(model_key) {
        let owner = row
            .get(column)
            .and_then(Value::as_str)
            .and_then(|value| Uuid::parse_str(value).ok());
        if owner.is_none()
            || bindings
                .iter()
                .filter_map(|field| field.media)
                .any(|media| Some(media.owner) != owner)
        {
            return false;
        }
    }
    registry
        .reserved_media_fields(model_key)
        .iter()
        .all(|name| {
            let Some(binding) = bindings.iter().find(|field| field.field == *name) else {
                return false;
            };
            match (row.get(*name), binding.media) {
                (Some(Value::Null), None) => true,
                (Some(Value::String(value)), Some(media)) => {
                    Uuid::parse_str(value).ok() == Some(media.id)
                }
                _ => false,
            }
        })
}

fn same_bindings(actual: &[BoundMedia], expected: &[BoundMedia]) -> bool {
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
