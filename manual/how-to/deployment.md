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

`fexu check --deploy` checks exact HTTPS origin syntax (no path, credentials, query or fragment), separate CSRF/MFA keys, explicit IP peers for trusted proxies, and database/migration readiness without applying migrations. Standard access logs use route templates, not dynamic path values or query strings; application logs and caller-supplied request IDs must not contain secrets.

## Check worker polling

This optional check requires the development worker and CLI. Leave `FEXU_WORKER_HEARTBEAT_DIR` unset for a pre-start check. The CLI then reports worker status as information only.

1. Provision an existing private directory on a local runtime filesystem. Use a separate directory for each deployment, database and handler pool. Only trusted workers should have write access. Anyone who can create files there can imitate a worker.
2. Set `FEXU_WORKER_HEARTBEAT_DIR` to its absolute path for the supervised worker. In containers, share a volume with the check process and mount it read-only there. Use the absolute mount path in each container.
3. Start the worker after migrations. Wait for the first completed poll, then run the check with the same directory and the other deployment settings.

```sh
FEXU_WORKER_HEARTBEAT_DIR=/run/fexu/mail fexu check --deploy
```

Look for `[OK] deploy.worker`. This means at least one worker in that pool completed a queue poll within 240 seconds. Missing or stale evidence, disabled jobs with a configured check, or an invalid directory returns exit code 1. Check the supervisor, permissions, volume mapping and clock before restarting a worker. The check never creates or deletes markers.

A graceful stop normally removes the worker's marker. After a crash the last poll can still count for four minutes. Clean up abandoned markers with the pool stopped. Keep monitoring queue age, failed jobs and individual processes. One recent poll cannot establish delivery or coverage of every handler.

### Rehearse worker recovery

Use a disposable staging pool and a harmless job with a known handler. Disable automatic restart for the outage window, then restore the supervisor policy before ending the exercise. Keep the web server and database running.

1. Confirm `[OK] deploy.worker` and record the queue depth. Stop the last worker abruptly and submit the test job. Record its ID.
2. Wait more than 240 seconds. Require `[ERROR] deploy.worker` and exit code 1 from the same check. Confirm `/readyz` is healthy and the job is pending with zero attempts.
3. Restart the pool through its supervisor. Verify a fresh poll and inspect the same job with `fexu jobs inspect <id>`. Confirm it succeeded and check that the backlog drains.
4. Stop the worker gracefully. Its marker should disappear immediately. Restore normal supervision, verify polling again and retain the commit, timings and redacted results.

The [Docker test](https://github.com/Iam-Sanja/fexu-rs/blob/main/deploy/README.md#worker-outage-drill) exercises the timeout and queue recovery with an in-memory notification. Repeat the rehearsal with the mount permissions and restart policy you plan to use.

## Handle an interrupted order

A lost HTTP response leaves the outcome uncertain. Before resubmitting, identify the operation using the application's order reference and check committed records. If payment, inventory or fulfillment systems were involved, reconcile their records as well.

- If the order and all expected lines committed, resume from that order.
- If rollback is confirmed and there are no outstanding external effects, submit once and verify the resulting order and lines.
- If the result is partial or uncertain, pause retries and resolve the discrepancy. A working readiness endpoint cannot establish the outcome of an earlier request.

The [Docker drill](https://github.com/Iam-Sanja/fexu-rs/blob/main/deploy/README.md#interrupted-order-drill) covers a Myshop order interrupted before commit and a lost response after a successful retry. Replaying that [form draft](../topics/auth-and-admin.md#retry-a-form-draft) returns HTTP 409. Verify the saved order separately because a conflict alone cannot prove success. For a new admin record without a draft, keep the original form or the same API key when retrying. Check that the restored database includes the corresponding audit entry. If the backup predates the save or history has been pruned, reconcile the record before retrying.

For a storefront, also rehearse a lost response after commit using disposable data and sandbox integrations. Check that repeating the same operation cannot create a second charge or reservation.

## Restore the database and media together

Use an isolated environment with a new database and an empty volume. Keep the original data intact until the restored application has passed verification.

1. Pause incoming writes and stop the app, workers and cleanup tasks. Wait for in-flight storage work to settle. Record the application revision, storage namespace and snapshot time.
2. While writers remain stopped, back up PostgreSQL and the complete media root, including hidden files and metadata. Protect the backups and integrity records. Verify the pair before restoring either part.
3. Restore into separate targets. Compare file paths and hashes. Confirm the runtime user can read and write the restored directory and that the application uses the intended database and volume.
4. Start only the isolated copy. Download a known private file as its owner, compare its bytes and filename, and check that anonymous access is refused. Reconcile [storage records and quotas](../topics/storage.md#offline-backup-and-restore-of-local-media) before reopening writes.

If a check fails, keep writers stopped and retain the original snapshot. Record the failure and retry with fresh targets. The [Compose exercise](https://github.com/Iam-Sanja/fexu-rs/blob/main/deploy/README.md#database-and-media-restore) uses disposable data. Repeat the checks with your own backup system and permissions.

## Check direct HTTP on a development LAN

Use an isolated network and disposable accounts. HTTP exposes credentials and session cookies to network observers. Keep production behind HTTPS.

1. Choose a reachable server address, for example `192.168.10.20:3000`. Limit access to the test client. Configure `FEXU_ALLOWED_ORIGINS=http://192.168.10.20:3000`. The bind address inside a container can differ from this public URL.
2. Use development mode with Secure cookies and proxy trust disabled for this HTTP check only. Open the exact URL on a second device with a fresh browser profile. Sign in, create one test record and confirm the redirect stays on that origin.
3. In developer tools, verify the Host includes the external port and the POST Origin includes the scheme. Use the same address consistently. A different port or alias is a different origin. Check for HTTP 403 on a write from an unlisted origin.
4. Remove the test account and stop the HTTP listener. Repeat the [HTTPS checks](#verify-the-public-origin-in-a-browser) separately for deployment.

The [automated LAN test](https://github.com/Iam-Sanja/fexu-rs/blob/main/deploy/README.md#direct-http-on-a-virtual-lan) uses a virtual network. It cannot verify your firewall, Wi-Fi isolation or Nginx Proxy Manager configuration.

## Verify the public origin in a browser

Use a fresh browser profile on an isolated staging system. Open the public HTTPS address through the proxy, sign in and check the session cookie flags in developer tools. Confirm that `Secure` and `HttpOnly` are set. Save one disposable record and verify that the redirect stays on the public origin. Check the saved record before retrying.

In Nginx Proxy Manager, use the public hostname and the external HTTPS port when configuring the application origin. The upstream address and port belong to the proxy connection. If a form returns 403, compare the browser's Origin header with the configured scheme, host and port before changing the allowlist. Keep CSRF checks enabled. If a browser sends `Origin: null` under `no-referrer`, check for `Sec-Fetch-Site: same-origin`. Never add `null` to the origin allowlist.

### Check the proxy settings

For example, if the browser opens `https://shop.example.test:8443`, include that exact origin in `FEXU_ALLOWED_ORIGINS`. The upstream might be `app:8080`. Keep that internal address out of the public origin list. Omitting `:8443` identifies a different origin.

If multiple clients share a login rate limit, check which immediate peer the application sees. Only enable `FEXU_TRUST_PROXY` when you control that peer and it replaces untrusted client address headers. List the peer explicitly in `FEXU_TRUSTED_PROXIES`. Changing this setting cannot fix a rejected browser origin.

The [Compose browser check](https://github.com/Iam-Sanja/fexu-rs/blob/main/deploy/README.md#https-browser-check) uses Caddy on localhost. Repeat the checks on your own staging proxy before rollout.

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
