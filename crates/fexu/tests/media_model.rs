//! Reserved media form saves using generated model DTOs and scoped row locks.

use fexu::core::{DatabaseKind, FexuError, FexuModel, QueryScope, ScopeValue};
use fexu::db::{ModelRepository, PatchField};
use fexu::forms::{
    bind_media, create_media_model, delete_media_model, finish_reserved_media, update_media_model,
    FormContext, FormValues, MediaField, ReservedMediaFinishError,
};
use fexu::sea_orm::{ConnectionTrait, DatabaseBackend, Statement, TransactionTrait};
use fexu::storage::{
    BoundMedia, DetachedMediaPolicy, ImageLimits, LocalStorage, MediaPolicy, MediaRef, OwnerAccess,
    ReferenceLedger, ReferencedSaveFailure, Storage, UploadState,
};
use fexu::uuid::Uuid;
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Debug, fexu::FexuModel, fexu::serde::Serialize, fexu::serde::Deserialize)]
#[fexu(
    table = "media_documents",
    admin = true,
    permissions = "media_documents"
)]
struct MediaDocument {
    #[field(primary_key, auto)]
    id: Uuid,
    owner: Uuid,
    file: Option<Uuid>,
}

#[derive(Debug, fexu::FexuModel, fexu::serde::Serialize, fexu::serde::Deserialize)]
#[fexu(
    table = "media_list_rows",
    admin = true,
    permissions = "media_list_rows"
)]
struct MediaListRow {
    #[field(primary_key, auto)]
    id: Uuid,
    title: String,
    file: Option<Uuid>,
}

#[derive(Debug, fexu::FexuModel, fexu::serde::Serialize, fexu::serde::Deserialize)]
#[fexu(
    table = "media_link_rows",
    admin = true,
    permissions = "media_link_rows"
)]
struct MediaLinkRow {
    #[field(primary_key, auto)]
    id: Uuid,
    #[field(foreign_key = "media_list_rows.id", on_delete = "restrict")]
    target: Uuid,
}

#[derive(Debug, fexu::FexuModel, fexu::serde::Serialize, fexu::serde::Deserialize)]
#[fexu(
    table = "media_table_parents",
    admin = true,
    permissions = "media_table_parents"
)]
struct MediaTableParent {
    #[field(primary_key, auto)]
    id: Uuid,
    title: String,
}

#[derive(Debug, fexu::FexuModel, fexu::serde::Serialize, fexu::serde::Deserialize)]
#[fexu(
    table = "media_table_children",
    admin = true,
    permissions = "media_table_children"
)]
struct MediaTableChild {
    #[field(primary_key, auto)]
    id: Uuid,
    #[field(foreign_key = "media_table_parents.id", on_delete = "restrict")]
    parent: Uuid,
    title: String,
    file: Option<Uuid>,
}

#[derive(Debug, fexu::FexuForm)]
#[form(model = MediaDocument, media = "file")]
struct MediaDocumentForm {
    owner: String,
}

fn project(row: &MediaDocument) -> Vec<BoundMedia> {
    vec![BoundMedia {
        field: "file".into(),
        media: row.file.map(|id| MediaRef {
            owner: row.owner,
            id,
        }),
    }]
}

fn payload(row: &MediaDocument, bound: &[BoundMedia]) -> Result<MediaDocumentUpdate, FexuError> {
    let file = match bound[0].media {
        Some(media) if media.owner == row.owner => PatchField::Value(media.id),
        Some(_) => return Err(FexuError::Forbidden),
        None => PatchField::Null,
    };
    Ok(MediaDocumentUpdate {
        owner: PatchField::Missing,
        file,
    })
}

async fn admin_response(
    port: u16,
    method: &'static str,
    path: String,
    session: &fexu::auth::IssuedSession,
    content_type: &'static str,
    body: String,
) -> (u16, Option<String>) {
    let body = if content_type == "application/x-www-form-urlencoded" && method == "POST" {
        if body.is_empty() {
            format!("csrf_token={}", session.csrf_token)
        } else {
            format!("{body}&csrf_token={}", session.csrf_token)
        }
    } else {
        body
    };
    let headers = format!(
        "Cookie: fexu_session={}\r\nx-csrf-token: {}\r\n",
        session.token, session.csrf_token
    );
    tokio::task::spawn_blocking(move || {
        use std::io::{BufRead, BufReader, Write};
        let mut stream = std::net::TcpStream::connect(("127.0.0.1", port)).unwrap();
        stream
            .set_read_timeout(Some(std::time::Duration::from_secs(30)))
            .unwrap();
        write!(
            stream,
            "{method} {path} HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\n{headers}\r\n{body}",
            body.len()
        )
        .unwrap();
        let mut status = String::new();
        let mut reader = BufReader::new(stream);
        reader.read_line(&mut status).unwrap();
        let status = status.split_whitespace().nth(1).unwrap().parse().unwrap();
        let mut location = None;
        loop {
            let mut line = String::new();
            if reader.read_line(&mut line).unwrap() == 0 || line == "\r\n" {
                break;
            }
            if let Some((name, value)) = line.split_once(':') {
                if name.eq_ignore_ascii_case("location") {
                    location = Some(value.trim().to_owned());
                }
            }
        }
        (status, location)
    })
    .await
    .unwrap()
}

async fn admin_request(
    port: u16,
    method: &'static str,
    path: String,
    session: &fexu::auth::IssuedSession,
    content_type: &'static str,
    body: String,
) -> u16 {
    admin_response(port, method, path, session, content_type, body)
        .await
        .0
}

async fn admin_html(port: u16, path: &str, session: &fexu::auth::IssuedSession) -> String {
    let path = path.to_owned();
    let cookie = session.token.clone();
    tokio::task::spawn_blocking(move || {
        use std::io::{Read, Write};
        let mut stream = std::net::TcpStream::connect(("127.0.0.1", port)).unwrap();
        stream
            .set_read_timeout(Some(std::time::Duration::from_secs(30)))
            .unwrap();
        write!(
            stream,
            "GET {path} HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\nCookie: fexu_session={cookie}\r\n\r\n"
        )
        .unwrap();
        let mut response = String::new();
        stream.read_to_string(&mut response).unwrap();
        response
    })
    .await
    .unwrap()
}

async fn list_edit_boundary(
    db: &fexu::db::driver::DatabaseConnection,
    auth: &fexu::auth::AuthService,
    session: &fexu::auth::IssuedSession,
) {
    let registry = fexu::admin::AdminRegistry::new()
        .add::<MediaListRow>()
        .add::<MediaLinkRow>();
    let model = registry.find("media_list_rows").unwrap();
    let ordinary = fexu::admin::ModelAdmin::new("media_list_rows")
        .list_display(&["title"])
        .list_editable(&["title"])
        .check(model.meta(), model.columns())
        .unwrap();
    let reserved = fexu::admin::ModelAdmin::new("media_list_rows")
        .list_display(&["title"])
        .list_editable(&["title"])
        .reserved_media(&["file"])
        .check(model.meta(), model.columns())
        .unwrap();
    let ordinary = registry
        .clone()
        .configure(ordinary)
        .unwrap()
        .seal()
        .unwrap();
    let reserved = registry.configure(reserved).unwrap().seal().unwrap();
    let row = MediaListRow::create(
        db,
        MediaListRowCreate {
            title: "Original".into(),
            file: None,
        },
    )
    .await
    .unwrap();
    let path = "/admin/models/media_list_rows";
    for (registry, editable) in [(ordinary, true), (reserved, false)] {
        let app = fexu::App::new(db.clone())
            .with_auth(auth.clone())
            .with_admin(registry);
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let server = tokio::spawn(async move { axum::serve(listener, app.into_router()).await });
        let response = admin_html(port, path, session).await;
        assert!(response.starts_with("HTTP/1.1 200"));
        assert_eq!(response.contains("data-row-save="), editable);
        let html = response.replace("&#x2F;", "/");
        assert_eq!(html.contains(&format!("href=\"{path}/new\"")), editable);
        let relation = admin_html(port, "/admin/models/media_link_rows/new", session).await;
        assert!(relation.starts_with("HTTP/1.1 200"));
        assert!(relation.contains("data-related=\"view\""));
        for control in ["add", "change", "delete"] {
            assert_eq!(
                relation.contains(&format!("data-related=\"{control}\"")),
                editable,
                "relation control {control}"
            );
        }
        if !editable {
            let status = admin_request(
                port,
                "POST",
                format!("{path}/{}/row", row.id),
                session,
                "application/x-www-form-urlencoded",
                "title=Forged".into(),
            )
            .await;
            assert_eq!(status, 404);
        }
        server.abort();
        let _ = server.await;
    }
    let unchanged = MediaListRow::get(db, row.id).await.unwrap().unwrap();
    assert_eq!(unchanged.title, "Original");
    assert_eq!(unchanged.file, None);
}

async fn related_table_boundary(
    db: &fexu::db::driver::DatabaseConnection,
    auth: &fexu::auth::AuthService,
    session: &fexu::auth::IssuedSession,
) {
    let registry = fexu::admin::AdminRegistry::new()
        .add::<MediaTableParent>()
        .add::<MediaTableChild>();
    let parent_model = registry.find("media_table_parents").unwrap();
    let parent_config = fexu::admin::ModelAdmin::new("media_table_parents")
        .related_table("documents", "media_table_children", "parent", "Documents")
        .check(parent_model.meta(), parent_model.columns())
        .unwrap();
    let child_model = registry.find("media_table_children").unwrap();
    let child_config = fexu::admin::ModelAdmin::new("media_table_children")
        .reserved_media(&["file"])
        .check(child_model.meta(), child_model.columns())
        .unwrap();
    let registry = registry.configure(parent_config).unwrap();
    let ordinary = registry.clone().seal().unwrap();
    let reserved = registry.configure(child_config).unwrap().seal().unwrap();
    let parent = MediaTableParent::create(
        db,
        MediaTableParentCreate {
            title: "Parent".into(),
        },
    )
    .await
    .unwrap();
    let child = MediaTableChild::create(
        db,
        MediaTableChildCreate {
            parent: parent.id,
            title: "Related document".into(),
            file: None,
        },
    )
    .await
    .unwrap();
    let path = format!("/admin/models/media_table_parents/{}", parent.id);
    let child_path = format!("/admin/models/media_table_children/{}", child.id);
    for (registry, writable) in [(ordinary, true), (reserved, false)] {
        let app = fexu::App::new(db.clone())
            .with_auth(auth.clone())
            .with_admin(registry);
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let server = tokio::spawn(async move { axum::serve(listener, app.into_router()).await });
        let response = admin_html(port, &path, session).await;
        assert!(response.starts_with("HTTP/1.1 200"));
        let html = response.replace("&#x2F;", "/");
        assert!(html.contains(&format!("href=\"{child_path}\"")));
        assert_eq!(
            html.contains("href=\"/admin/models/media_table_children/new\""),
            writable
        );
        server.abort();
        let _ = server.await;
    }
}

async fn reserved_admin_http_boundary(
    db: &fexu::db::driver::DatabaseConnection,
    auth: &fexu::auth::AuthService,
    registry: fexu::admin::AdminRegistry,
    password: &str,
    row: &MediaDocument,
) {
    let session = auth
        .login("media-admin@example.test", password, "127.0.0.1")
        .await
        .unwrap();
    list_edit_boundary(db, auth, &session).await;
    related_table_boundary(db, auth, &session).await;
    // Stage a real bulk deletion before the reserved-media declaration takes effect.
    let old_app = fexu::App::new(db.clone())
        .with_auth(auth.clone())
        .with_admin(fexu::admin::AdminRegistry::new().add::<MediaDocument>());
    let old_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let old_port = old_listener.local_addr().unwrap().port();
    let old_server =
        tokio::spawn(async move { axum::serve(old_listener, old_app.into_router()).await });
    let form = "application/x-www-form-urlencoded";
    let html = "/admin/models/media_documents";
    let id = row.id;
    let (status, location) = admin_response(
        old_port,
        "POST",
        format!("{html}/bulk"),
        &session,
        form,
        format!("action=delete&ids={id}"),
    )
    .await;
    assert_eq!(status, 303);
    let draft = location.unwrap();
    assert!(draft.starts_with(&format!("{html}/bulk/")));
    assert_eq!(
        admin_request(
            old_port,
            "GET",
            draft.clone(),
            &session,
            form,
            String::new()
        )
        .await,
        200
    );
    old_server.abort();
    let _ = old_server.await;

    let app = fexu::App::new(db.clone())
        .with_auth(auth.clone())
        .with_admin(registry);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let server = tokio::spawn(async move { axum::serve(listener, app.into_router()).await });
    let count = MediaDocument::list(db).await.unwrap().data.len();
    let json = "application/json";
    let api = "/admin/api/models/media_documents/records";
    let forged = Uuid::new_v4();
    let payload = fexu::serde_json::json!({"owner": row.owner, "file": forged}).to_string();
    let fields = format!("owner={}&file={forged}", row.owner);
    for (method, path, content_type, body, expected) in [
        ("GET", api.to_owned(), json, String::new(), 200),
        ("GET", format!("{api}/{id}"), json, String::new(), 200),
        ("POST", api.to_owned(), json, payload.clone(), 403),
        ("PATCH", format!("{api}/{id}"), json, payload, 403),
        ("DELETE", format!("{api}/{id}"), json, String::new(), 403),
        ("POST", format!("{html}/new"), form, fields.clone(), 403),
        ("POST", format!("{html}/{id}"), form, fields, 403),
        (
            "POST",
            format!("{html}/draft"),
            form,
            "pick_field=file".into(),
            403,
        ),
        (
            "POST",
            format!("{html}/{id}/draft"),
            form,
            "pick_field=file".into(),
            403,
        ),
        ("GET", draft.clone(), form, String::new(), 404),
        ("POST", draft, form, "confirm=1".into(), 422),
        (
            "POST",
            format!("{html}/{id}/delete"),
            form,
            String::new(),
            404,
        ),
        (
            "POST",
            format!("{html}/bulk"),
            form,
            format!("action=delete&ids={id}"),
            422,
        ),
    ] {
        let status = admin_request(port, method, path.clone(), &session, content_type, body).await;
        assert_eq!(status, expected, "{method} {path}");
    }
    let unchanged = MediaDocument::get(db, id).await.unwrap().unwrap();
    assert_eq!(unchanged.owner, row.owner);
    assert_eq!(unchanged.file, row.file);
    assert_eq!(MediaDocument::list(db).await.unwrap().data.len(), count);
    server.abort();
    let _ = server.await;
}

async fn contract(url: &str) {
    let db = fexu::db::connect(url).await.unwrap();
    let backend = db.get_database_backend();
    let kind = match backend {
        DatabaseBackend::Sqlite => DatabaseKind::Sqlite,
        DatabaseBackend::Postgres => DatabaseKind::Postgres,
        _ => unreachable!(),
    };
    db.execute(Statement::from_string(
        backend,
        MediaDocument::schema_sql(kind),
    ))
    .await
    .unwrap();
    db.execute(Statement::from_string(
        backend,
        MediaListRow::schema_sql(kind),
    ))
    .await
    .unwrap();
    db.execute(Statement::from_string(
        backend,
        MediaLinkRow::schema_sql(kind),
    ))
    .await
    .unwrap();
    db.execute(Statement::from_string(
        backend,
        MediaTableParent::schema_sql(kind),
    ))
    .await
    .unwrap();
    db.execute(Statement::from_string(
        backend,
        MediaTableChild::schema_sql(kind),
    ))
    .await
    .unwrap();
    let ledger = ReferenceLedger::new(db.clone());
    ledger.initialize().await.unwrap();
    let root = std::env::temp_dir().join(format!("fexu-media-model-{}", Uuid::new_v4()));
    let storage = LocalStorage::open(&root, 64, &["text/plain"]).unwrap();
    ledger.bind_storage(&storage).await.unwrap();
    let reopened_ledger = ReferenceLedger::new(db.clone());
    reopened_ledger.initialize().await.unwrap();
    reopened_ledger.bind_storage(&storage).await.unwrap();
    let owner = Uuid::new_v4();
    let document = MediaDocument::create(&db, MediaDocumentCreate { owner, file: None })
        .await
        .unwrap();
    let id = document.id;
    let scope = QueryScope::Equals {
        column: "owner",
        value: ScopeValue::Uuid(owner),
    };
    let policy = MediaPolicy {
        max_bytes: 64,
        max_request_bytes: 128,
        file_types: &["text/plain"],
        image_limits: ImageLimits {
            max_bytes: 64,
            max_width: 8,
            max_height: 8,
            max_pixels: 64,
        },
    };
    let mut values = FormValues::default();
    values.insert("owner", owner.to_string());
    let context = FormContext::create();
    let forged = {
        let mut input = values.clone();
        input.insert("file", Uuid::new_v4().to_string());
        input
    };
    assert!(MediaDocumentForm::from_submit_with_media(
        &forged,
        &context,
        owner,
        owner,
        &OwnerAccess,
        &policy,
        &[MediaField::file("file")],
    )
    .is_err());
    assert!(MediaDocumentForm::from_submit_with_media(
        &values,
        &context,
        owner,
        owner,
        &OwnerAccess,
        &policy,
        &[MediaField::file("owner")],
    )
    .is_err());
    let (typed, _) = MediaDocumentForm::from_submit_with_media(
        &values,
        &context,
        owner,
        owner,
        &OwnerAccess,
        &policy,
        &[MediaField::file("file")],
    )
    .unwrap();
    assert_eq!(typed.owner, owner.to_string());
    let body = format!(
        "--bound\r\nContent-Disposition: form-data; name=\"owner\"\r\n\r\n{owner}\r\n\
         --bound\r\nContent-Disposition: form-data; name=\"file\"; filename=\"note.txt\"\r\n\
         Content-Type: text/plain\r\n\r\ndata\r\n--bound--\r\n"
    );
    let parts =
        fexu::forms::read_media_parts("multipart/form-data; boundary=bound", body.as_bytes(), 4096)
            .unwrap();
    let plan = || {
        MediaDocumentForm::from_multipart(
            &parts,
            &context,
            owner,
            owner,
            &OwnerAccess,
            &policy,
            &[MediaField::file("file")],
        )
        .unwrap()
        .1
    };
    for (name, value) in [
        ("file", "forged-id"),
        ("file__clear", "1"),
        ("file__clear", "invalid"),
        ("unexpected", "value"),
        ("owner", "duplicate"),
    ] {
        let mut rejected = parts.clone();
        rejected.text.push((name.into(), value.into()));
        assert!(MediaDocumentForm::from_multipart(
            &rejected,
            &context,
            owner,
            owner,
            &OwnerAccess,
            &policy,
            &[MediaField::file("file")],
        )
        .is_err());
    }
    let mut rejected = parts.clone();
    rejected.files[0].field = "unexpected".into();
    assert!(MediaDocumentForm::from_multipart(
        &rejected,
        &context,
        owner,
        owner,
        &OwnerAccess,
        &policy,
        &[MediaField::file("file")],
    )
    .is_err());
    assert!(MediaDocumentForm::from_multipart(
        &parts,
        &context,
        owner,
        owner,
        &OwnerAccess,
        &policy,
        &[MediaField::file("file").readonly()],
    )
    .is_err());
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_secs() as i64;
    // A different storage root must fail before entering the model callback.
    let other_root = root.join("other");
    let other = LocalStorage::open(&other_root, 64, &["text/plain"]).unwrap();
    assert!(reopened_ledger.bind_storage(&other).await.is_err());
    assert!(reopened_ledger.verify_storage(&other).await.is_err());
    reopened_ledger.verify_storage(&storage).await.unwrap();
    let rejected = plan()
        .stage_referenced(&other, &reopened_ledger, now, 600)
        .await;
    assert!(matches!(rejected, Err(error) if error.candidates.is_empty()));
    assert!(!other_root.join(owner.to_string()).exists());
    let staged = plan()
        .stage_referenced(&storage, &ledger, now, 600)
        .await
        .unwrap();
    let rejected = staged
        .commit(&other, async |_, _, _| -> Result<(), FexuError> {
            panic!("different storage destination reached model callback")
        })
        .await
        .unwrap_err();
    assert!(matches!(rejected.failure, ReferencedSaveFailure::Ledger(_)));
    assert_eq!(rejected.candidates.len(), 1);
    let candidate = rejected.candidates[0];
    assert_eq!(
        ledger.upload_state(candidate).await.unwrap(),
        Some(UploadState::Staged)
    );
    assert!(!other.exists(owner, candidate.id).await.unwrap());
    assert!(storage.exists(owner, candidate.id).await.unwrap());
    // Recovery must reject a wrong destination before even inspecting state.
    let inspection = ledger.inspect_unresolved(&other, candidate).await;
    assert!(inspection.is_err());
    let recovery = ledger.recover_settled_upload(&other, candidate).await;
    assert!(recovery.is_err());
    let discard = ledger.abandon_unresolved_local(&other, candidate).await;
    assert!(discard.is_err());
    let settled = ledger
        .recover_settled_local_discard(&other, candidate)
        .await;
    assert!(settled.is_err());
    let adoption = ledger.adopt_legacy_quota(&other, candidate).await;
    assert!(adoption.is_err());
    assert!(!ledger.local_fence_requested(candidate).await.unwrap());
    assert_eq!(
        ledger.upload_state(candidate).await.unwrap(),
        Some(UploadState::Staged)
    );
    assert!(!other_root.join(owner.to_string()).exists());
    // A wrong cleanup destination must not retire an ID or record a receipt.
    ledger.abandon_upload(candidate).await.unwrap();
    assert!(ledger.cleanup_abandoned(&other, candidate).await.is_err());
    assert!(ledger
        .cleanup_local_residue(&other, candidate)
        .await
        .is_err());
    assert!(ledger
        .cleanup_abandoned_page(&other, None, 10)
        .await
        .is_err());
    assert!(ledger
        .cleanup_abandoned_batch(&other, None, 10, 1)
        .await
        .is_err());
    assert!(ledger
        .cleanup_local_quota_batch(&other, None, 10, 1)
        .await
        .is_err());
    assert!(ledger
        .cleanup_and_release_local_quota(&other, candidate)
        .await
        .is_err());
    assert!(ledger.cleanup_receipt(candidate).await.unwrap().is_none());
    assert!(!other_root.join(owner.to_string()).exists());
    assert!(storage.exists(owner, candidate.id).await.unwrap());
    assert!(ledger
        .cleanup_and_release_local_quota(&storage, candidate)
        .await
        .unwrap());
    assert!(ledger.cleanup_receipt(candidate).await.unwrap().is_some());
    assert!(!storage.exists(owner, candidate.id).await.unwrap());
    // Reopening the same canonical root is allowed.
    let reopened = LocalStorage::open(&root, 64, &["text/plain"]).unwrap();
    let staged = plan()
        .stage_referenced(&storage, &ledger, now, 600)
        .await
        .unwrap();
    let rejected = staged
        .commit_with_policy(&reopened, DetachedMediaPolicy::Retain, async |_, _, _| {
            Err::<(), _>("same destination")
        })
        .await
        .unwrap_err();
    assert!(matches!(
        rejected.failure,
        ReferencedSaveFailure::Model("same destination")
    ));
    // Creation uses the same transaction and verifies the actual returned row.
    let (created, created_report) = finish_reserved_media(
        plan(),
        &storage,
        &ledger,
        now,
        600,
        DetachedMediaPolicy::Retain,
        async |tx, previous, bound| {
            create_media_model(tx, previous, bound, project, |bindings| {
                Ok(MediaDocumentCreate {
                    owner,
                    file: bindings[0].media.map(|media| media.id),
                })
            })
            .await
        },
    )
    .await
    .unwrap();
    let created_media = created_report.bound[0].media.unwrap();
    assert_eq!(created.file, Some(created_media.id));
    assert_eq!(
        ledger.upload_state(created_media).await.unwrap(),
        Some(UploadState::Committed)
    );
    let failed_create = finish_reserved_media(
        plan(),
        &storage,
        &ledger,
        now,
        600,
        DetachedMediaPolicy::Retain,
        async |tx, previous, bound| {
            create_media_model(tx, previous, bound, project, |_| {
                Ok(MediaDocumentCreate { owner, file: None })
            })
            .await
        },
    )
    .await
    .unwrap_err();
    let ReservedMediaFinishError::Save(error) = failed_create else {
        panic!("expected create binding failure");
    };
    assert!(matches!(
        error.failure,
        ReferencedSaveFailure::Model(FexuError::Validation(_))
    ));
    assert_eq!(error.candidates.len(), 1);
    assert_eq!(
        ledger.upload_state(error.candidates[0]).await.unwrap(),
        Some(UploadState::Staged)
    );
    let rows = db
        .query_all(Statement::from_string(
            backend,
            "SELECT id FROM media_documents",
        ))
        .await
        .unwrap();
    assert_eq!(rows.len(), 2);

    let (saved, report) = finish_reserved_media(
        plan(),
        &storage,
        &ledger,
        now,
        600,
        DetachedMediaPolicy::Retain,
        async |tx, previous, bound| {
            update_media_model(tx, id, &scope, previous, bound, project, payload).await
        },
    )
    .await
    .unwrap();
    let media = report.bound[0].media.unwrap();
    assert_eq!(saved.file, Some(media.id));
    assert_eq!(
        ledger.upload_state(media).await.unwrap(),
        Some(UploadState::Committed)
    );
    for denied_scope in [scope.clone(), QueryScope::None] {
        let failed = finish_reserved_media(
            plan(),
            &storage,
            &ledger,
            now,
            600,
            DetachedMediaPolicy::Retain,
            async |tx, previous, bound| {
                update_media_model(tx, id, &denied_scope, previous, bound, project, payload).await
            },
        )
        .await
        .unwrap_err();
        let ReservedMediaFinishError::Save(error) = failed else {
            panic!("expected model error");
        };
        assert!(matches!(error.failure, ReferencedSaveFailure::Model(_)));
        assert_eq!(error.candidates.len(), 1);
        assert_eq!(
            ledger.upload_state(error.candidates[0]).await.unwrap(),
            Some(UploadState::Staged)
        );
    }
    let existing = bind_media(
        owner,
        owner,
        &OwnerAccess,
        &policy,
        &[MediaField::file("file").existing(created_media)],
    )
    .unwrap();
    let rejected = finish_reserved_media(
        existing,
        &storage,
        &ledger,
        now,
        600,
        DetachedMediaPolicy::Retain,
        async |tx, previous, bound| {
            create_media_model(tx, previous, bound, project, |_| {
                panic!("existing media reached create payload")
            })
            .await
        },
    )
    .await
    .unwrap_err();
    assert!(matches!(
        rejected,
        ReservedMediaFinishError::Save(error)
            if matches!(error.failure, ReferencedSaveFailure::Model(FexuError::Validation(_)))
    ));
    let stored = MediaDocument::get(&db, id).await.unwrap().unwrap();
    assert_eq!(stored.file, Some(media.id));
    assert_eq!(storage.read(owner, media.id).await.unwrap().1, b"data");
    // A second cooperating model shares the committed upload.
    let tx = db.begin().await.unwrap();
    let shared = MediaDocument::create_tx(
        &tx,
        MediaDocumentCreate {
            owner,
            file: Some(media.id),
        },
    )
    .await
    .unwrap();
    ReferenceLedger::attach(&tx, media).await.unwrap();
    tx.commit().await.unwrap();

    let previous = project(&stored);
    for denied_scope in [QueryScope::None, scope.clone()] {
        let tx = db.begin().await.unwrap();
        let stale = vec![BoundMedia {
            field: "file".into(),
            media: None,
        }];
        let denied = delete_media_model(
            &tx,
            id,
            &denied_scope,
            &stale,
            project,
            DetachedMediaPolicy::Cleanup,
        )
        .await;
        assert!(denied.is_err());
        tx.rollback().await.unwrap();
    }

    let tx = db.begin().await.unwrap();
    let detached = delete_media_model(
        &tx,
        id,
        &scope,
        &previous,
        project,
        DetachedMediaPolicy::Cleanup,
    )
    .await
    .unwrap();
    assert_eq!(detached, vec![media]);
    tx.rollback().await.unwrap();
    assert!(MediaDocument::get(&db, id).await.unwrap().is_some());

    let tx = db.begin().await.unwrap();
    delete_media_model(
        &tx,
        id,
        &scope,
        &previous,
        project,
        DetachedMediaPolicy::Cleanup,
    )
    .await
    .unwrap();
    tx.commit().await.unwrap();
    assert!(MediaDocument::get(&db, id).await.unwrap().is_none());
    assert_eq!(
        ledger.upload_state(media).await.unwrap(),
        Some(UploadState::Committed)
    );

    let tx = db.begin().await.unwrap();
    delete_media_model(
        &tx,
        shared.id,
        &scope,
        &project(&shared),
        project,
        DetachedMediaPolicy::Cleanup,
    )
    .await
    .unwrap();
    tx.commit().await.unwrap();
    assert_eq!(
        ledger.upload_state(media).await.unwrap(),
        Some(UploadState::Abandoned)
    );
    assert_eq!(storage.read(owner, media.id).await.unwrap().1, b"data");

    let tx = db.begin().await.unwrap();
    delete_media_model(
        &tx,
        created.id,
        &scope,
        &project(&created),
        project,
        DetachedMediaPolicy::Retain,
    )
    .await
    .unwrap();
    tx.commit().await.unwrap();
    assert_eq!(
        ledger.upload_state(created_media).await.unwrap(),
        Some(UploadState::Committed)
    );
    assert_eq!(
        storage.read(owner, created_media.id).await.unwrap().1,
        b"data"
    );

    // An unenrolled reference makes detachment fail after the row delete.
    let unknown = Uuid::new_v4();
    let invalid = MediaDocument::create(
        &db,
        MediaDocumentCreate {
            owner,
            file: Some(unknown),
        },
    )
    .await
    .unwrap();
    let tx = db.begin().await.unwrap();
    assert!(delete_media_model(
        &tx,
        invalid.id,
        &scope,
        &project(&invalid),
        project,
        DetachedMediaPolicy::Cleanup,
    )
    .await
    .is_err());
    tx.rollback().await.unwrap();
    assert!(MediaDocument::get(&db, invalid.id).await.unwrap().is_some());

    // Custom admin updates use the existing registry and audit transaction.
    fexu::auth::apply_migrations(&db).await.unwrap();
    let auth = fexu::auth::AuthService::new(db.clone(), fexu::auth::AuthConfig::development());
    let test_password = Uuid::new_v4().to_string();
    let account = auth
        .create_user("media-admin@example.test", &test_password, true, true)
        .await
        .unwrap();
    let user = fexu::auth::AuthUser {
        id: account.id,
        email: account.email,
        is_active: true,
        is_staff: true,
        is_superuser: true,
        session_id: Uuid::new_v4(),
    };
    let state = fexu::auth::AppState {
        db: db.clone(),
        auth: Some(auth),
        mail: None,
    };
    let registry = fexu::admin::AdminRegistry::new().add::<MediaDocument>();
    let model = registry.find("media_documents").unwrap();
    let checked = fexu::admin::ModelAdmin::new("media_documents")
        .reserved_media(&["file"])
        .reserved_media_owner("owner")
        .check(model.meta(), model.columns())
        .unwrap();
    let registry = registry.configure(checked).unwrap().seal().unwrap();
    assert_eq!(registry.reserved_media_fields("media_documents"), &["file"]);
    assert_eq!(
        registry.reserved_media_owner("media_documents"),
        Some("owner")
    );
    let model = registry.find("media_documents").unwrap();
    assert!(registry
        .actions_for(model.meta(), model.columns())
        .is_empty());
    let row = MediaDocument::create(&db, MediaDocumentCreate { owner, file: None })
        .await
        .unwrap();
    reserved_admin_http_boundary(
        &db,
        state.auth.as_ref().unwrap(),
        registry.clone(),
        &test_password,
        &row,
    )
    .await;
    let project_json = |value: &fexu::serde_json::Value| {
        let row: MediaDocument = fexu::serde_json::from_value(value.clone()).unwrap();
        project(&row)
    };
    let build = |_: &fexu::serde_json::Value, bound: &[BoundMedia]| {
        let mut body = fexu::serde_json::Map::new();
        body.insert(
            "file".into(),
            fexu::serde_json::json!(bound[0].media.unwrap().id),
        );
        Ok(body)
    };
    // A configured model cannot omit declared media or stage undeclared fields.
    for field in ["owner", "unexpected"] {
        let wrong_plan = bind_media(
            owner,
            owner,
            &OwnerAccess,
            &policy,
            &[MediaField::file(field).upload("note.txt", None, b"data")],
        )
        .unwrap();
        assert!(matches!(
            fexu::admin::update_reserved_admin_media(
                &state,
                &registry,
                &user,
                "media_documents",
                row.id,
                wrong_plan,
                &storage,
                &ledger,
                now,
                600,
                DetachedMediaPolicy::Retain,
                |_| panic!("invalid plan must not reach projection"),
                |_, _| panic!("invalid plan must not reach payload"),
            )
            .await,
            Err(fexu::admin::AdminMediaError::Access(FexuError::Validation(
                _
            )))
        ));
    }
    let wrong_plan = bind_media(owner, owner, &OwnerAccess, &policy, &[]).unwrap();
    assert!(matches!(
        fexu::admin::create_reserved_admin_media(
            &state,
            &registry,
            &user,
            "media_documents",
            wrong_plan,
            &storage,
            &ledger,
            now,
            600,
            |_| panic!("invalid plan must not reach projection"),
            |_| panic!("invalid plan must not reach payload"),
        )
        .await,
        Err(fexu::admin::AdminMediaError::Access(FexuError::Validation(
            _
        )))
    ));
    assert!(matches!(
        fexu::admin::delete_reserved_admin_media(
            &state,
            &registry,
            &user,
            "media_documents",
            row.id,
            &[],
            |_| panic!("invalid projection must not reach row access"),
            DetachedMediaPolicy::Retain,
        )
        .await,
        Err(FexuError::Validation(_))
    ));
    assert!(MediaDocument::get(&db, row.id).await.unwrap().is_some());
    let mut denied = user.clone();
    denied.is_staff = false;
    assert!(matches!(
        fexu::admin::update_reserved_admin_media(
            &state,
            &registry,
            &denied,
            "media_documents",
            row.id,
            plan(),
            &storage,
            &ledger,
            now,
            600,
            DetachedMediaPolicy::Retain,
            project_json,
            build,
        )
        .await,
        Err(fexu::admin::AdminMediaError::Access(FexuError::Forbidden))
    ));
    let (_, admin_report) = fexu::admin::update_reserved_admin_media(
        &state,
        &registry,
        &user,
        "media_documents",
        row.id,
        plan(),
        &storage,
        &ledger,
        now,
        600,
        DetachedMediaPolicy::Retain,
        project_json,
        build,
    )
    .await
    .unwrap();
    let admin_media = admin_report.bound[0].media.unwrap();
    assert_eq!(
        MediaDocument::get(&db, row.id).await.unwrap().unwrap().file,
        Some(admin_media.id)
    );
    assert_eq!(
        ledger.upload_state(admin_media).await.unwrap(),
        Some(UploadState::Committed)
    );
    let events = db
        .query_all(Statement::from_string(
            backend,
            format!("SELECT id FROM {}", fexu::auth::ADMIN_AUDIT),
        ))
        .await
        .unwrap();
    assert_eq!(events.len(), 1);
    // A caller projection cannot hide a real stored UUID.
    let pretend_empty = |_: &fexu::serde_json::Value| {
        vec![BoundMedia {
            field: "file".into(),
            media: None,
        }]
    };
    let failed = fexu::admin::update_reserved_admin_media(
        &state,
        &registry,
        &user,
        "media_documents",
        row.id,
        plan(),
        &storage,
        &ledger,
        now,
        600,
        DetachedMediaPolicy::Retain,
        pretend_empty,
        |_, _| panic!("stale stored UUID must not reach payload"),
    )
    .await
    .unwrap_err();
    let fexu::admin::AdminMediaError::Save(ReservedMediaFinishError::Save(error)) = failed else {
        panic!("expected stored UUID validation failure");
    };
    assert!(matches!(error.failure, ReferencedSaveFailure::Model(_)));
    assert_eq!(error.candidates.len(), 1);
    assert_eq!(
        ledger.upload_state(error.candidates[0]).await.unwrap(),
        Some(UploadState::Staged)
    );
    assert!(matches!(
        fexu::admin::delete_reserved_admin_media(
            &state,
            &registry,
            &user,
            "media_documents",
            row.id,
            &pretend_empty(&fexu::serde_json::Value::Null),
            pretend_empty,
            DetachedMediaPolicy::Cleanup,
        )
        .await,
        Err(FexuError::Validation(_))
    ));
    assert_eq!(
        MediaDocument::get(&db, row.id).await.unwrap().unwrap().file,
        Some(admin_media.id)
    );
    assert_eq!(
        ledger.upload_state(admin_media).await.unwrap(),
        Some(UploadState::Committed)
    );
    let create_body = |bound: &[BoundMedia]| {
        let mut body = fexu::serde_json::Map::new();
        body.insert("owner".into(), fexu::serde_json::json!(owner));
        body.insert(
            "file".into(),
            fexu::serde_json::json!(bound[0].media.unwrap().id),
        );
        Ok(body)
    };
    // Even a projection that echoes the proposed UUID cannot mask a wrong write.
    let claimed = std::sync::Mutex::new(None);
    let failed = fexu::admin::create_reserved_admin_media(
        &state,
        &registry,
        &user,
        "media_documents",
        plan(),
        &storage,
        &ledger,
        now,
        600,
        |_| {
            vec![BoundMedia {
                field: "file".into(),
                media: *claimed.lock().unwrap(),
            }]
        },
        |bound| {
            *claimed.lock().unwrap() = bound[0].media;
            let mut body = create_body(bound)?;
            body.insert("file".into(), fexu::serde_json::Value::Null);
            Ok(body)
        },
    )
    .await
    .unwrap_err();
    let fexu::admin::AdminMediaError::Save(ReservedMediaFinishError::Save(error)) = failed else {
        panic!("expected incorrect created UUID failure");
    };
    assert!(matches!(error.failure, ReferencedSaveFailure::Model(_)));
    assert_eq!(error.candidates.len(), 1);
    assert_eq!(
        ledger.upload_state(error.candidates[0]).await.unwrap(),
        Some(UploadState::Staged)
    );
    // The right media UUID cannot be committed under a different row owner.
    let wrong_owner = Uuid::new_v4();
    let failed = fexu::admin::create_reserved_admin_media(
        &state,
        &registry,
        &user,
        "media_documents",
        plan(),
        &storage,
        &ledger,
        now,
        600,
        |value| {
            let mut projected = project_json(value);
            projected[0].media = projected[0].media.map(|media| MediaRef {
                owner,
                id: media.id,
            });
            projected
        },
        |bound| {
            let mut body = create_body(bound)?;
            body.insert("owner".into(), fexu::serde_json::json!(wrong_owner));
            Ok(body)
        },
    )
    .await
    .unwrap_err();
    let fexu::admin::AdminMediaError::Save(ReservedMediaFinishError::Save(error)) = failed else {
        panic!("expected wrong row owner failure");
    };
    assert!(matches!(error.failure, ReferencedSaveFailure::Model(_)));
    assert_eq!(error.candidates.len(), 1);
    assert_eq!(
        ledger.upload_state(error.candidates[0]).await.unwrap(),
        Some(UploadState::Staged)
    );
    let (created, report) = fexu::admin::create_reserved_admin_media(
        &state,
        &registry,
        &user,
        "media_documents",
        plan(),
        &storage,
        &ledger,
        now,
        600,
        project_json,
        create_body,
    )
    .await
    .unwrap();
    let created: MediaDocument = fexu::serde_json::from_value(created).unwrap();
    let created_media = report.bound[0].media.unwrap();
    assert_eq!(created.file, Some(created_media.id));
    assert_eq!(
        ledger.upload_state(created_media).await.unwrap(),
        Some(UploadState::Committed)
    );
    let previous = project(&created);
    let stale = vec![BoundMedia {
        field: "file".into(),
        media: None,
    }];
    assert!(fexu::admin::delete_reserved_admin_media(
        &state,
        &registry,
        &user,
        "media_documents",
        created.id,
        &stale,
        project_json,
        DetachedMediaPolicy::Cleanup,
    )
    .await
    .is_err());
    let detached = fexu::admin::delete_reserved_admin_media(
        &state,
        &registry,
        &user,
        "media_documents",
        created.id,
        &previous,
        project_json,
        DetachedMediaPolicy::Cleanup,
    )
    .await
    .unwrap();
    assert_eq!(detached, vec![created_media]);
    assert!(MediaDocument::get(&db, created.id).await.unwrap().is_none());
    assert_eq!(
        ledger.upload_state(created_media).await.unwrap(),
        Some(UploadState::Abandoned)
    );
    assert_eq!(
        storage.read(owner, created_media.id).await.unwrap().1,
        b"data"
    );
    let events = db
        .query_all(Statement::from_string(
            backend,
            format!("SELECT id FROM {}", fexu::auth::ADMIN_AUDIT),
        ))
        .await
        .unwrap();
    assert_eq!(events.len(), 3);
    // Removing the audit table forces a real DB error, independent of runtime threads.
    db.execute_unprepared(&format!("DROP TABLE {}", fexu::auth::ADMIN_AUDIT))
        .await
        .unwrap();
    let replacement = bind_media(
        owner,
        owner,
        &OwnerAccess,
        &policy,
        &[MediaField::file("file")
            .existing(admin_media)
            .upload("note.txt", None, b"data")],
    )
    .unwrap();
    let failed = fexu::admin::update_reserved_admin_media(
        &state,
        &registry,
        &user,
        "media_documents",
        row.id,
        replacement,
        &storage,
        &ledger,
        now,
        600,
        DetachedMediaPolicy::Retain,
        project_json,
        build,
    )
    .await
    .unwrap_err();
    let fexu::admin::AdminMediaError::Save(ReservedMediaFinishError::Save(error)) = failed else {
        panic!("expected audit failure");
    };
    assert!(matches!(error.failure, ReferencedSaveFailure::Model(_)));
    assert_eq!(error.candidates.len(), 1);
    assert_eq!(
        ledger.upload_state(error.candidates[0]).await.unwrap(),
        Some(UploadState::Staged)
    );
    assert_eq!(
        MediaDocument::get(&db, row.id).await.unwrap().unwrap().file,
        Some(admin_media.id)
    );
    let previous = project(&MediaDocument::get(&db, row.id).await.unwrap().unwrap());
    assert!(fexu::admin::delete_reserved_admin_media(
        &state,
        &registry,
        &user,
        "media_documents",
        row.id,
        &previous,
        project_json,
        DetachedMediaPolicy::Cleanup,
    )
    .await
    .is_err());
    assert_eq!(
        MediaDocument::get(&db, row.id).await.unwrap().unwrap().file,
        Some(admin_media.id)
    );
    assert_eq!(
        ledger.upload_state(admin_media).await.unwrap(),
        Some(UploadState::Committed)
    );
    let failed = fexu::admin::create_reserved_admin_media(
        &state,
        &registry,
        &user,
        "media_documents",
        plan(),
        &storage,
        &ledger,
        now,
        600,
        project_json,
        create_body,
    )
    .await
    .unwrap_err();
    let fexu::admin::AdminMediaError::Save(ReservedMediaFinishError::Save(error)) = failed else {
        panic!("expected create audit failure");
    };
    assert!(matches!(error.failure, ReferencedSaveFailure::Model(_)));
    assert_eq!(error.candidates.len(), 1);
    assert_eq!(
        ledger.upload_state(error.candidates[0]).await.unwrap(),
        Some(UploadState::Staged)
    );
    drop(state);
    drop(ledger);
    db.close().await.unwrap();
    std::fs::remove_dir_all(root).unwrap();
}

#[tokio::test]
async fn sqlite_generated_media_model_contract() {
    contract("sqlite::memory:").await;
}

#[tokio::test]
#[ignore = "requires disposable PostgreSQL"]
async fn postgres_generated_media_model_contract() {
    let url = std::env::var("DATABASE_URL").unwrap();
    let fixture = fexu::db::DisposablePostgres::create(&url).await.unwrap();
    contract(fixture.url()).await;
    fixture.drop_database().await.unwrap();
}
