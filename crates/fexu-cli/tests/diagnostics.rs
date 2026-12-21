//! Diagnostics and upgrades use disposable projects. Protected databases are not touched.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

fn root() -> PathBuf {
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let id = COUNTER.fetch_add(1, Ordering::Relaxed);
    let path = std::env::temp_dir().join(format!("fexu-v021-{nanos}-{id}"));
    std::fs::create_dir_all(path.join("migrations")).unwrap();
    std::fs::create_dir_all(path.join("media")).unwrap();
    path
}

fn fexu(directory: &Path) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_fexu"));
    command.current_dir(directory).env("FEXU_LOCALE", "de").env(
        "DATABASE_URL",
        format!(
            "sqlite://{}/missing.sqlite?mode=rwc",
            directory.to_string_lossy().replace('\\', "/")
        ),
    );
    command
}

fn output(command: &mut Command) -> std::process::Output {
    command.output().expect("fexu")
}

fn text(output: &std::process::Output) -> String {
    format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    )
}

fn write_project(directory: &Path) {
    std::fs::write(
        directory.join("fexu.toml"),
        "migrations_dir = \"migrations\"\n\n[project]\ndefault_locale = \"de\"\n",
    )
    .unwrap();
    std::fs::write(
        directory.join("Cargo.toml"),
        "[package]\nname = \"legacy\"\nversion = \"0.1.0\"\n\n[dependencies]\nfexu = { path = \"vendor/fexu\", features = [\"admin-ui\"] }\n",
    )
    .unwrap();
    std::fs::write(directory.join("secret.txt"), "do not touch").unwrap();
    std::fs::create_dir_all(directory.join("src")).unwrap();
    std::fs::write(directory.join("src/main.rs"), "fn main() {}\n").unwrap();
    std::fs::write(directory.join("src/lib.rs"), "\n").unwrap();
}

fn empty_sqlite(path: &Path) {
    // SQLite accepts an existing zero-byte file as an empty test database.
    std::fs::File::create(path).expect("create empty SQLite test file");
}

#[test]
fn cli_help_is_english_without_a_locale_override() {
    let directory = root();
    write_project(&directory);
    let result = fexu(&directory)
        .env_remove("FEXU_LOCALE")
        .args(["new", "--help"])
        .output()
        .expect("CLI help");
    assert!(result.status.success());
    let help = String::from_utf8_lossy(&result.stdout);
    assert!(help.contains("Creates a project or an app"), "{help}");
    assert!(help.contains("project") && help.contains("app"), "{help}");
    let result = fexu(&directory)
        .args(["new", "project", "--help"])
        .output()
        .unwrap();
    assert!(result.status.success());
    let help = String::from_utf8_lossy(&result.stdout);
    assert!(
        help.contains("--apps-dir") && help.contains("--template"),
        "{help}"
    );
    assert!(!help.contains("Erzeugt"), "{help}");
    let _ = std::fs::remove_dir_all(directory);
}

#[test]
fn status_is_read_only_and_shows_auth_and_app() {
    let directory = root();
    let database = directory.join("app.sqlite");
    std::fs::write(
        directory.join("schema.json"),
        r#"{"format_version":1,"tables":[{"name":"products","columns":[{"name":"id","type":"i64","primary_key":true,"nullable":false}]}]}"#,
    )
    .unwrap();
    let made = output(
        fexu(&directory)
            .args(["migrate", "make", "initial", "--schema-file"])
            .arg(directory.join("schema.json"))
            .arg("--migrations-dir")
            .arg(directory.join("migrations")),
    );
    assert!(made.status.success(), "{}", text(&made));
    empty_sqlite(&database);
    let before = std::fs::read(&database).unwrap();
    let url = format!(
        "sqlite://{}?mode=rwc",
        database.to_string_lossy().replace('\\', "/")
    );
    let status = output(
        fexu(&directory)
            .args([
                "migrate",
                "status",
                "--database-url",
                &url,
                "--migrations-dir",
            ])
            .arg(directory.join("migrations")),
    );
    let body = text(&status);
    assert!(status.status.success(), "{body}");
    assert!(body.contains("Auth-Migrationen:"), "{body}");
    assert!(body.contains("App-Migrationen:"), "{body}");
    assert!(body.contains("0001_initial  ausstehend"), "{body}");
    assert!(body.contains("0002_admin_journal  ausstehend"), "{body}");
    assert!(body.contains("0003_audit_operation  ausstehend"), "{body}");
    assert!(body.contains("migration.auth.pending"), "{body}");
    assert!(body.contains("migration.app.pending"), "{body}");
    assert!(body.contains("migration.history.missing"), "{body}");
    assert!(body.contains("was not loaded"), "{body}");
    assert!(!body.contains("entspricht dem letzten"), "{body}");
    assert!(body.contains("fexu migrate up"), "{body}");
    assert_eq!(std::fs::read(&database).unwrap(), before);
    assert!(!directory.join("missing.sqlite").exists());
    let _ = std::fs::remove_dir_all(&directory);
}

#[test]
fn check_strict_doctor_and_dev_warn_without_writing() {
    let directory = root();
    write_project(&directory);
    let database = directory.join("app.sqlite");
    empty_sqlite(&database);
    let before = std::fs::read(&database).unwrap();
    let url = format!(
        "sqlite://{}?mode=rwc",
        database.to_string_lossy().replace('\\', "/")
    );
    let loose = output(
        fexu(&directory)
            .env("DATABASE_URL", &url)
            .env("FEXU_CHECK_SKIP_CARGO", "1")
            .args(["check"]),
    );
    let loose_text = text(&loose);
    assert!(loose.status.success(), "{loose_text}");
    assert!(loose_text.contains("[WARN]"), "{loose_text}");
    assert!(
        loose_text.contains("migration.auth.pending"),
        "{loose_text}"
    );
    assert!(
        loose_text.contains("project.dependency.admin_ui"),
        "{loose_text}"
    );
    assert!(!loose_text.contains("muss entfernt"), "{loose_text}");

    let strict = output(
        fexu(&directory)
            .env("DATABASE_URL", &url)
            .env("FEXU_CHECK_SKIP_CARGO", "1")
            .args(["check", "--strict"]),
    );
    assert_eq!(strict.status.code(), Some(2), "{}", text(&strict));

    let doctor = output(fexu(&directory).env("DATABASE_URL", &url).arg("doctor"));
    let doctor_text = text(&doctor);
    assert!(doctor.status.success(), "{doctor_text}");
    assert!(doctor_text.contains("Fexu Doctor"), "{doctor_text}");
    assert!(doctor_text.contains("fexu migrate up"), "{doctor_text}");

    std::fs::write(
        directory.join("Cargo.toml"),
        "[dependencies]\nfexu = { path = \"vendor/fexu\" }\n",
    )
    .unwrap();
    let dev = output(fexu(&directory).env("DATABASE_URL", &url).arg("dev"));
    let dev_text = text(&dev);
    assert!(!dev.status.success(), "{dev_text}");
    assert!(dev_text.contains("[WARN]"), "{dev_text}");
    assert!(dev_text.contains("fexu migrate up"), "{dev_text}");
    assert_eq!(std::fs::read(&database).unwrap(), before);
    assert_eq!(
        std::fs::read_to_string(directory.join("secret.txt")).unwrap(),
        "do not touch"
    );
    let _ = std::fs::remove_dir_all(&directory);
}

fn deploy_check(directory: &Path) -> Command {
    let key = || uuid::Uuid::new_v4().simple().to_string().repeat(2);
    let mut command = fexu(directory);
    command
        .args(["check", "--deploy"])
        .env_remove("BIND_ADDRESS")
        .env_remove("FEXU_CHECK_SKIP_CARGO")
        .env_remove("FEXU_CHECK_SKIP_SCHEMA")
        .env_remove("FEXU_SCHEMA_FILE")
        .env_remove("FEXU_WORKER_HEARTBEAT_DIR")
        .env("FEXU_ENV", "production")
        .env("FEXU_DEBUG", "false")
        .env("FEXU_ALLOWED_ORIGINS", "https://app.example.test")
        .env("FEXU_TRUST_PROXY", "false")
        .env("FEXU_COOKIE_SECURE", "true")
        .env("FEXU_CSRF_SECRET", key())
        .env("FEXU_MFA_KEY", key());
    command
}

#[test]
fn deploy_does_not_execute_the_project_schema_command() {
    let directory = root();
    write_project(&directory);
    std::fs::write(
        directory.join("fexu.toml"),
        "migrations_dir = \"migrations\"\nschema_command = \"echo ran > schema-ran.txt\"\n",
    )
    .unwrap();
    let database = directory.join("missing.sqlite");
    empty_sqlite(&database);
    let marker = directory.join("schema-ran.txt");
    let result = output(&mut deploy_check(&directory));
    let body = text(&result);
    assert_eq!(result.status.code(), Some(1), "{body}");
    assert!(body.contains("migration.pending"), "{body}");
    assert!(body.contains("[WARN] deploy.schema"), "{body}");
    assert!(!marker.exists());
    assert_eq!(std::fs::metadata(&database).unwrap().len(), 0);

    // Control: the ordinary check still invokes the same configured command.
    let ordinary = output(
        fexu(&directory)
            .env_remove("FEXU_SCHEMA_FILE")
            .env_remove("FEXU_CHECK_SKIP_SCHEMA")
            .env("FEXU_CHECK_SKIP_CARGO", "1")
            .arg("check"),
    );
    assert!(!ordinary.status.success());
    assert!(marker.is_file());
    std::fs::remove_dir_all(directory).unwrap();
}

#[test]
fn deploy_checks_a_generated_project_without_cargo_or_writes() {
    let parent = root();
    let created = output(fexu(&parent).args(["new", "project", "Probe"]));
    assert!(created.status.success(), "{}", text(&created));
    let project = parent.join("Probe");
    let database = project.join("missing.sqlite");
    let snapshot = project.join("schema.json");
    std::fs::write(
        &snapshot,
        r#"{"format_version":1,"tables":[{"name":"products","columns":[{"name":"id","type":"i64","primary_key":true,"nullable":false}]}]}"#,
    )
    .unwrap();
    let made = output(
        fexu(&project)
            .args(["migrate", "make", "initial", "--schema-file"])
            .arg(&snapshot),
    );
    assert!(made.status.success(), "{}", text(&made));
    let up = output(fexu(&project).args(["migrate", "up"]));
    assert!(up.status.success(), "{}", text(&up));
    let before = std::fs::read(&database).unwrap();

    // The generated manifest enables debug and configures a Cargo schema command.
    // FEXU_DEBUG=false must take precedence, even on a host without a toolchain.
    let check = || {
        let mut command = deploy_check(&project);
        command.env("PATH", &project);
        command
    };
    let loose = output(&mut check());
    assert!(loose.status.success(), "{}", text(&loose));
    assert!(text(&loose).contains("[WARN] deploy.schema"));
    assert!(text(&loose).contains("[INFO] deploy.build"));
    let debug = output(check().env("FEXU_DEBUG", "true"));
    assert_eq!(debug.status.code(), Some(1), "{}", text(&debug));
    assert!(text(&debug).contains("[ERROR] deploy.debug"));
    let strict = output(check().arg("--strict"));
    assert_eq!(strict.status.code(), Some(2), "{}", text(&strict));

    let loaded = output(check().env("FEXU_SCHEMA_FILE", &snapshot).arg("--strict"));
    assert!(loaded.status.success(), "{}", text(&loaded));
    assert!(text(&loaded).contains("deploy.schema Loaded"));
    assert!(!text(&loaded).contains("Running cargo check"));

    std::fs::write(&snapshot, r#"{"format_version":1,"tables":[]}"#).unwrap();
    let drift = output(check().env("FEXU_SCHEMA_FILE", &snapshot).arg("--strict"));
    assert_eq!(drift.status.code(), Some(2), "{}", text(&drift));
    assert!(text(&drift).contains("migration.schema_conflict"));
    assert_eq!(std::fs::read(&database).unwrap(), before);
    assert!(!project.join("Cargo.lock").exists());
    assert!(!project.join("target").exists());
    std::fs::remove_dir_all(parent).unwrap();
}

#[test]
fn deploy_worker_heartbeat_is_optional_read_only_and_redacted() {
    let directory = root();
    write_project(&directory);
    let up = output(fexu(&directory).args(["migrate", "up"]));
    assert!(up.status.success(), "{}", text(&up));
    let absent = output(&mut deploy_check(&directory));
    assert!(text(&absent).contains("[INFO] deploy.worker"));

    let pool = directory.join("private-worker-path");
    let check =
        |path: &Path| output(deploy_check(&directory).env("FEXU_WORKER_HEARTBEAT_DIR", path));
    let reject = |result: std::process::Output| {
        let body = text(&result);
        assert_eq!(result.status.code(), Some(1), "{body}");
        assert!(body.contains("[ERROR] deploy.worker"), "{body}");
        assert!(!body.contains("private-worker-path"));
    };
    reject(check(&pool));
    assert!(!pool.exists());
    std::fs::create_dir(&pool).unwrap();
    reject(check(&pool));
    std::fs::File::create(pool.join("fexu-worker-invalid.live")).unwrap();
    let marker = pool.join(format!("fexu-worker-{}.live", uuid::Uuid::new_v4()));
    std::fs::write(&marker, b"private-worker-path").unwrap();
    reject(check(&pool));
    let file = std::fs::File::create(&marker).unwrap();
    file.set_modified(UNIX_EPOCH).unwrap();
    reject(check(&pool));
    let future = SystemTime::now() + std::time::Duration::from_secs(300);
    file.set_modified(future).unwrap();
    reject(check(&pool));
    file.set_modified(SystemTime::now()).unwrap();
    drop(file);
    let before = marker.metadata().unwrap().modified().unwrap();
    let ok = check(&pool);
    assert!(ok.status.success(), "{}", text(&ok));
    assert!(text(&ok).contains("[OK] deploy.worker"));
    assert!(!text(&ok).contains("private-worker-path"));
    assert_eq!(before, marker.metadata().unwrap().modified().unwrap());
    reject(check(Path::new("private-worker-path")));
    let manifest = directory.join("fexu.toml");
    let original = std::fs::read_to_string(&manifest).unwrap();
    let disabled = format!("{original}\n[jobs]\nenabled = false\n");
    std::fs::write(&manifest, disabled).unwrap();
    reject(check(&pool));
    std::fs::write(&manifest, original).unwrap();
    #[cfg(unix)]
    {
        let link = directory.join("link");
        std::os::unix::fs::symlink(&pool, &link).unwrap();
        reject(check(&link));
        reject(check(&link.join("")));
        reject(check(&link.join(".")));
        let target = directory.join("target-file");
        std::fs::rename(&marker, &target).unwrap();
        std::os::unix::fs::symlink(&target, &marker).unwrap();
        reject(check(&pool));
    }
    std::fs::remove_dir_all(directory).unwrap();
}

#[test]
fn deploy_rejects_bad_snapshots_without_showing_contents_or_paths() {
    let directory = root();
    write_project(&directory);
    empty_sqlite(&directory.join("missing.sqlite"));
    let snapshot = directory.join("private-snapshot.json");
    for expected in ["Cannot read", "Invalid"] {
        let result = output(
            deploy_check(&directory)
                .env("FEXU_SCHEMA_FILE", &snapshot)
                .env("FEXU_CHECK_SKIP_SCHEMA", "1"),
        );
        let body = text(&result);
        assert_eq!(result.status.code(), Some(1), "{body}");
        assert!(body.contains(&format!("{expected} FEXU_SCHEMA_FILE")));
        assert!(!body.contains("private-snapshot"));
        assert!(!body.contains("private-value"));
        std::fs::write(&snapshot, r#"{"format_version":"private-value"}"#).unwrap();
    }
    std::fs::remove_dir_all(directory).unwrap();
}

#[test]
fn upgrade_check_dry_run_and_yes_keep_unknown_files() {
    let directory = root();
    write_project(&directory);
    let secret = std::fs::read(directory.join("secret.txt")).unwrap();
    let checked = output(fexu(&directory).args(["upgrade", "--check"]));
    let checked_text = text(&checked);
    assert!(checked.status.success(), "{checked_text}");
    assert!(
        checked_text.contains("project.template.legacy"),
        "{checked_text}"
    );
    assert!(
        checked_text.contains("project.dependency.path"),
        "{checked_text}"
    );
    assert!(!directory.join(".fexu").exists(), "{checked_text}");

    let dry = output(fexu(&directory).args(["upgrade", "--dry-run"]));
    let dry_text = text(&dry);
    assert!(dry.status.success(), "{dry_text}");
    assert!(
        dry_text.contains("upgrade.plan.add .fexu/project.json"),
        "{dry_text}"
    );
    assert!(dry_text.contains("Geplante Dateiänderungen"), "{dry_text}");
    assert!(!directory.join(".fexu").exists());

    let applied = output(fexu(&directory).args(["upgrade", "--yes"]));
    assert!(applied.status.success(), "{}", text(&applied));
    let manifest = std::fs::read(directory.join(".fexu/project.json")).unwrap();
    assert!(std::str::from_utf8(&manifest).unwrap().contains("legacy"));
    assert_eq!(std::fs::read(directory.join("secret.txt")).unwrap(), secret);

    let again = output(fexu(&directory).args(["upgrade", "--yes"]));
    assert!(again.status.success(), "{}", text(&again));
    assert_eq!(
        std::fs::read(directory.join(".fexu/project.json")).unwrap(),
        manifest
    );
    let _ = std::fs::remove_dir_all(&directory);
}

#[test]
fn upgrade_does_not_replace_a_modified_file() {
    let directory = root();
    write_project(&directory);
    std::fs::create_dir_all(directory.join(".fexu")).unwrap();
    std::fs::write(directory.join("README.md"), "eigene fassung").unwrap();
    std::fs::write(
        directory.join(".fexu/project.json"),
        "{\n  \"format\": 1,\n  \"template_version\": \"0.21\",\n  \"origin\": \"generated\",\n  \"template\": \"api\",\n  \"files\": [{ \"path\": \"README.md\", \"sha256\": \"deadbeef\" }]\n}\n",
    )
    .unwrap();
    let denied = output(fexu(&directory).args(["upgrade", "--yes"]));
    let denied_text = text(&denied);
    assert_eq!(denied.status.code(), Some(1), "{denied_text}");
    assert!(
        denied_text.contains("project.file.modified"),
        "{denied_text}"
    );
    assert_eq!(
        std::fs::read_to_string(directory.join("README.md")).unwrap(),
        "eigene fassung"
    );
    let _ = std::fs::remove_dir_all(&directory);
}

#[test]
fn invalid_database_is_not_reported_as_current() {
    let directory = root();
    write_project(&directory);
    let database = directory.join("broken.sqlite");
    let bytes = b"keine sqlite datenbank";
    std::fs::write(&database, bytes).unwrap();
    let status = output(
        fexu(&directory)
            .args(["migrate", "status", "--database-url"])
            .arg(format!(
                "sqlite://{}?mode=ro",
                database.to_string_lossy().replace('\\', "/")
            ))
            .arg("--migrations-dir")
            .arg(directory.join("migrations")),
    );
    let body = text(&status);
    assert_eq!(status.status.code(), Some(1), "{body}");
    assert!(body.contains("migration.database.unavailable"), "{body}");
    assert!(!body.contains("Konflikte: keine"), "{body}");
    assert!(!body.contains("fully migrated"), "{body}");
    assert_eq!(std::fs::read(&database).unwrap(), bytes);
    let _ = std::fs::remove_dir_all(&directory);
}

#[test]
fn missing_database_file_is_not_created() {
    let directory = root();
    write_project(&directory);
    let missing = directory.join("missing.sqlite");
    let status = output(
        fexu(&directory)
            .args(["migrate", "status", "--database-url"])
            .arg(format!(
                "sqlite://{}?mode=rwc",
                missing.to_string_lossy().replace('\\', "/")
            ))
            .arg("--migrations-dir")
            .arg(directory.join("migrations")),
    );
    let body = text(&status);
    assert_eq!(status.status.code(), Some(1), "{body}");
    assert!(body.contains("migration.database.missing"), "{body}");
    assert!(!missing.exists());
    let _ = std::fs::remove_dir_all(&directory);
}
