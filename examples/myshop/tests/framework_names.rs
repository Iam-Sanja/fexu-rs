//! Fresh framework schemas. PostgreSQL requires an empty disposable database.

use fexu::sea_orm::{ConnectionTrait, DatabaseBackend, DatabaseConnection, Statement};
use std::collections::BTreeSet;

async fn tables(db: &DatabaseConnection) -> BTreeSet<String> {
    let sql = match db.get_database_backend() {
        DatabaseBackend::Sqlite => "SELECT name FROM sqlite_master WHERE type = 'table' AND name NOT LIKE 'sqlite_%'",
        DatabaseBackend::Postgres => "SELECT table_name AS name FROM information_schema.tables WHERE table_schema = 'public' AND table_type = 'BASE TABLE'",
        _ => unreachable!(),
    };
    db.query_all(Statement::from_string(db.get_database_backend(), sql))
        .await
        .unwrap()
        .into_iter()
        .map(|row| row.try_get("", "name").unwrap())
        .collect()
}

fn retired_brand(value: &str) -> bool {
    let bytes = value.to_ascii_lowercase().into_bytes();
    let older = [102, 101, 114, 114, 117, 109];
    let previous = [102, 101, 114, 114, 105, 111, 120, 105, 100];
    bytes.windows(older.len()).any(|window| window == older)
        || bytes
            .windows(previous.len())
            .any(|window| window == previous)
}

async fn initialize(db: &DatabaseConnection) -> BTreeSet<String> {
    assert!(
        tables(db).await.is_empty(),
        "Use an empty disposable database"
    );
    let migrations = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("migrations");
    let auth_files = fexu::auth::embedded_migrations().unwrap();
    let jobs_files = fexu::jobs::embedded_migrations().unwrap();
    let before = fexu::migrations::inspect_framework(
        db,
        &auth_files,
        &jobs_files,
        fexu::jobs::JOB_HISTORY,
        &migrations,
        None,
        &[],
    )
    .await
    .unwrap();
    assert_eq!(before.pending_auth(), 10);
    assert_eq!(before.pending_jobs(), 2);
    assert_eq!(before.pending_app(), 6);
    assert!(!before.has_error());
    assert!(tables(db).await.is_empty(), "readiness must not write");

    assert_eq!(fexu::auth::apply_migrations(db).await.unwrap().len(), 10);
    assert_eq!(fexu::jobs::apply_migrations(db).await.unwrap().len(), 2);
    assert_eq!(
        fexu::migrations::apply_directory(db, &migrations, false)
            .await
            .unwrap()
            .applied
            .len(),
        6
    );
    let after = fexu::migrations::inspect_framework(
        db,
        &auth_files,
        &jobs_files,
        fexu::jobs::JOB_HISTORY,
        &migrations,
        None,
        &[],
    )
    .await
    .unwrap();
    assert_eq!(after.pending_auth(), 0);
    assert_eq!(after.pending_jobs(), 0);
    assert_eq!(after.pending_app(), 0);
    assert!(!after.has_error());
    assert_eq!(after.auth.lines.len(), 10);
    assert_eq!(after.jobs.lines.len(), 2);
    assert_eq!(after.app.lines.len(), 6);

    let names = tables(db).await;
    for name in [
        "_fexu_users",
        "_fexu_sessions",
        "_fexu_anonymous_sessions",
        "_fexu_roles",
        "_fexu_permissions",
        "_fexu_user_roles",
        "_fexu_role_permissions",
        "_fexu_admin_drafts",
        "_fexu_admin_audit",
        "_fexu_password_resets",
        "_fexu_password_reset_exchanges",
        "_fexu_mail_outbox",
        "_fexu_jobs",
        "_fexu_mfa_totp",
        "_fexu_recovery_codes",
        "_fexu_login_challenges",
        "_fexu_oidc_transactions",
        "_fexu_oidc_links",
        "_fexu_oidc_link_transactions",
        "_fexu_oidc_link_candidates",
        "_fexu_auth_migrations",
        "_fexu_job_migrations",
        "_fexu_migrations",
        "products",
        "categories",
        "internal_notes",
        "events",
        "orders",
        "order_lines",
    ] {
        assert!(names.contains(name), "missing table: {name}");
    }
    assert_eq!(names.len(), 29, "unexpected table in disposable database");
    assert!(!names.iter().any(|name| retired_brand(name)));
    assert!(fexu::auth::apply_migrations(db).await.unwrap().is_empty());
    assert!(fexu::jobs::apply_migrations(db).await.unwrap().is_empty());
    assert!(fexu::migrations::apply_directory(db, &migrations, false)
        .await
        .unwrap()
        .applied
        .is_empty());

    // A broken already-migrated database must not be reported as ready or repaired.
    db.execute(Statement::from_string(
        db.get_database_backend(),
        "DROP TABLE \"_fexu_jobs\"".to_owned(),
    ))
    .await
    .unwrap();
    let damaged = fexu::migrations::inspect_framework(
        db,
        &auth_files,
        &jobs_files,
        fexu::jobs::JOB_HISTORY,
        &migrations,
        None,
        &[],
    )
    .await
    .unwrap();
    assert_eq!(damaged.pending_jobs(), 0);
    assert!(damaged.has_error());
    assert!(damaged
        .jobs
        .conflicts
        .iter()
        .any(|conflict| { conflict.contains("_fexu_jobs") && conflict.contains("missing") }));
    assert!(!tables(db).await.contains("_fexu_jobs"));
    names
}

#[tokio::test]
async fn fresh_sqlite_initializes_auth_jobs_and_application() {
    let db = fexu::db::connect("sqlite::memory:").await.unwrap();
    initialize(&db).await;
}

#[tokio::test]
#[ignore = "requires DATABASE_URL pointing to an empty disposable PostgreSQL database"]
async fn fresh_postgres_initializes_auth_jobs_and_application() {
    let url = std::env::var("DATABASE_URL").expect("disposable PostgreSQL DATABASE_URL");
    let db = fexu::db::connect(&url).await.unwrap();
    let created = initialize(&db).await;
    // Drop only the verified tables created in the initially empty test database.
    for name in created {
        assert!(name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_'));
        db.execute(Statement::from_string(
            DatabaseBackend::Postgres,
            format!("DROP TABLE IF EXISTS \"{name}\" CASCADE"),
        ))
        .await
        .unwrap();
    }
    assert!(tables(&db).await.is_empty());
}
