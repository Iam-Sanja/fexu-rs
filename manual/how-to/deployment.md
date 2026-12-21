# Deploy with Docker and PostgreSQL

A production deployment needs a release build, a persistent PostgreSQL database, a protected application origin and durable storage for any uploaded files.

## Prepare the application

In the development CLI, separate the build from the deployment check. In a trusted build environment, generate the model snapshot from the same revision as the release binary. A generated project supports these commands.

```sh
fexu build
cargo run --quiet -- --print-schema > schema.json
```

Package the snapshot with the release. On the deployment host, use the matching CLI in the project directory with its manifest, migration files and database configuration. Run the following check against the existing database after any approved migrations.

```sh
FEXU_SCHEMA_FILE=./schema.json fexu check --deploy --strict
```

The check never launches Cargo or the configured schema command. It reads the effective debug setting, including `FEXU_DEBUG=false` when the generated manifest sets debug to true. A successful deployment check says nothing about whether the binary compiles. Verify the build separately.

| Result | Operator action |
| --- | --- |
| Exit 0 | Review the output. Without `--strict`, warnings may still be present. |
| Exit 2 | Strict mode found warnings. If `deploy.schema` reports a skipped comparison, supply the matching snapshot and run the check again. |
| Exit 1 | Correct the reported error. A missing or invalid file at the supplied path, an inaccessible database or pending required migrations blocks deployment. |

Omitting `FEXU_SCHEMA_FILE` skips the model comparison. This produces a warning if the project declares a schema command and an informational line otherwise. Migration history checks still run.

Review migrations and create a verified, restorable backup before `fexu migrate up` against an existing PostgreSQL database. `fexu build` builds the release executable but does not itself start a web server.

`fexu check --deploy` checks exact HTTPS origin syntax (no path, credentials, query or fragment), separate CSRF/MFA keys, explicit IP peers for trusted proxies, and database/migration readiness without applying migrations. It does not verify that a worker is running. Standard access logs use route templates, not dynamic path values or query strings; application logs and caller-supplied request IDs must not contain secrets.

## Deployment checklist

- Provide `DATABASE_URL` through a protected secret rather than a committed file.
- Keep application sessions and CSRF keys private. Production `FEXU_CSRF_SECRET` and `FEXU_MFA_KEY` are separate values.
- Use HTTPS at the reverse proxy; configure the public HTTPS origin consistently.
- Store uploaded files on a persistent volume, not only in the container's ephemeral filesystem.
- Use a dedicated PostgreSQL role/database and avoid exposing port 5432 publicly.
- Start the app only after compatible migrations have been applied.
- Validate login, logout, admin permissions, uploads and session persistence after a container restart.

The repository's disposable Myshop Compose example separates the runtime and migration roles, supplies both independent secrets, and mounts persistent media. See [the deployment example](https://github.com/Iam-Sanja/fexu-rs/tree/main/deploy) for the isolated smoke-test procedure. It is not a production backup or deployment template.

The generated project provides Rust application source, not a universal production Compose manifest for every infrastructure layout. Build a Compose file appropriate to your infrastructure and test it in an isolated environment before deploying to a live shop.

See [settings](../reference/settings.md), [migrations](../topics/migrations.md) and [auth/admin](../topics/auth-and-admin.md).
