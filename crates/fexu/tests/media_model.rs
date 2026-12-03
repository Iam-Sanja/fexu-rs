//! Reserved media form saves using generated model DTOs and scoped row locks.

use fexu::core::{DatabaseKind, FexuError, FexuModel, QueryScope, ScopeValue};
use fexu::db::{ModelRepository, PatchField};
use fexu::forms::{
    bind_media, create_media_model, finish_reserved_media, update_media_model, MediaField,
    ReservedMediaFinishError,
};
use fexu::sea_orm::{ConnectionTrait, DatabaseBackend, Statement};
use fexu::storage::{
    BoundMedia, DetachedMediaPolicy, ImageLimits, LocalStorage, MediaPolicy, MediaRef, OwnerAccess,
    ReferenceLedger, ReferencedSaveFailure, Storage, UploadState,
};
use fexu::uuid::Uuid;
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Debug, fexu::FexuModel, fexu::serde::Serialize, fexu::serde::Deserialize)]
#[fexu(table = "media_documents")]
struct MediaDocument {
    #[field(primary_key, auto)]
    id: Uuid,
    owner: Uuid,
    file: Option<Uuid>,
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
    let ledger = ReferenceLedger::new(db.clone());
    ledger.initialize().await.unwrap();
    let root = std::env::temp_dir().join(format!("fexu-media-model-{}", Uuid::new_v4()));
    let storage = LocalStorage::open(&root, 64, &["text/plain"]).unwrap();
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
    let plan = || {
        bind_media(
            owner,
            owner,
            &OwnerAccess,
            &policy,
            &[MediaField::file("file").upload("note.txt", None, b"data")],
        )
        .unwrap()
    };
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_secs() as i64;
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
