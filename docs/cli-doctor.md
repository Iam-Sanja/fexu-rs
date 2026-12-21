# Diagnostics and project checks

[Overview](index.md) · **Implemented file:** `crates/fexu-cli/src/diagnose.rs`.

## Purpose

`fexu doctor` checks the toolchain and project. `fexu check` validates configuration, migrations and compilation without changing application data.

## Responsible files

- `crates/fexu-cli/src/diagnose.rs`
- `crates/fexu-migrations/src/project.rs`

## Public interface

```powershell
fexu doctor
fexu check
fexu check --deploy
```

Status lines are `[INFO]`, `[OK]`, `[WARN]` and `[ERROR]`. An error gives exit code 1. `check --strict` gives exit code 2 if only warnings remain. Without `--strict`, warnings remain with Exitcode 0.

## Configuration

It reads `fexu.toml`. `DATABASE_URL` may replace the database entry. `check` rejects an empty `DATABASE_URL`. If `FEXU_CSRF_SECRET` is set, it must have 64 hex characters. Development can use a local key. Deployment checks require independent CSRF and MFA keys.

## Data flow

`doctor` runs `rustc --version` and `cargo --version`, then checks `fexu.toml`, `Cargo.toml`, `src/main.rs`, `src/lib.rs` and the migration directory. Existing databases are inspected read-only; a missing SQLite file produces a warning without being created. PostgreSQL connection failures are errors. For fullstack projects, it explains that the admin is embedded in the Rust binary and needs no Node.js. It does not infer storage route registration from `main.rs`.

`check` checks the environment, both migration histories and executes `cargo check`. If the database file is available and `schema_command` is set, it compares the model. `FEXU_CHECK_SKIP_SCHEMA=1` and `FEXU_CHECK_SKIP_CARGO=1` skip these steps in tests. It does not call `migrate up` and does not delete anything.

## Deployment mode

In the development workspace, `fexu check --deploy` inspects existing configuration, files and migration state. It runs neither Cargo nor `schema_command`, so build scripts and the application never run as part of this check. The `deploy.build` line reminds operators to check compilation separately. The effective debug value follows `FEXU_DEBUG` over `server.debug`.

- With [worker polling checks](../manual/how-to/deployment.md#check-worker-polling) enabled, `deploy.worker` returns an error if jobs are disabled, the directory is invalid or no marker is recent. Without `FEXU_WORKER_HEARTBEAT_DIR`, it reports an informational message even in strict mode.
- With `FEXU_SCHEMA_FILE`, the CLI reads the JSON snapshot and supplies it to migration inspection. Invalid or unreadable input returns exit code 1 without printing the path or contents.
- Without the variable, a configured schema command produces a `deploy.schema` warning. With no configured command, an informational line reports the missing model comparison.
- A warning alone returns 2 with `--strict` and 0 otherwise. Existing errors such as pending required migrations retain exit code 1.
- The development test switches `FEXU_CHECK_SKIP_CARGO` and `FEXU_CHECK_SKIP_SCHEMA` do not control deployment mode.

See the [build and deployment procedure](../manual/how-to/deployment.md#prepare-the-application).

## Error cases

| Case | Status |
|---|---|
| `rustc` or `cargo` is missing | Toolchain checks can fail. Deployment mode requires neither tool. |
|`fexu.toml` or `src/lib.rs` is missing| Error |
| `server.host` is `0.0.0.0` or `::` without `server.allow_wildcard_bind` | Error |
|SQLite file is missing| Warning |
| Docker is missing | Not an error; Docker is optional and is not probed. |
|Checksum conflict| Error in `check` |

`doctor` in the Fexu workspace itself reports missing `src/main.rs` and `src/lib.rs` because the workspace root is not an application. The command applies to generated projects and to `examples/myshop` only if there is a separate `fexu.toml` there. The workspace file remains valid for `migrate`.

A loopback `server.port` is probed with a bind that is released immediately. A busy port is a warning in `doctor` and an error in `fexu dev`. `fexu dev` prints that it does not apply migrations. A declared `[app.<name>]` with a missing migrations directory is an error. The command still does not load the app crate; `App::install` remains the registration.

## Security rules

Connection strings are never printed. `doctor` and `check` create neither SQLite files nor history tables; `check` writes no migrations.

## Examples

```powershell
cd demo
fexu doctor
fexu check
fexu check --strict
```

The same call form applies under Linux in the respective shell.

## Tests

`generator.rs` expects success in a fresh API project and an error after `src/lib.rs` is removed. The same file compares the migration bytes before and after `fexu check`.

## Limitations

A missing SQLite file is not created. If it exists, it is read with `mode=ro`. `doctor` and `check --deploy` skip `schema_command`. Plain `check` and `migrate status` compare the model if the file exists and a schema can be loaded. The joint report is published in [migration-diagnostics.md](migration-diagnostics.md).
