# Preparing to upgrade from Fexu 0.2.0 to 0.3.0

!!! warning "Development guide, not a released upgrade"
    Fexu 0.2.0 is the latest published release. The procedures below evaluate the 0.3.0 source checkout. They do not install 0.3.0 from crates.io or certify a production upgrade.

If you still use 0.1.2, see the [0.1.2 → 0.2.0 guide](upgrade-0.1.2-to-0.2.md) first.

## Rehearse on an isolated copy

1. Record your exact Fexu version, application commit, enabled features and database backend. Keep the 0.2.0 binary, source and lockfile so you can rehearse a rollback.
2. Take and verify backups of the database, applied migration files, uploads, and configuration. Preserve the session and CSRF secrets in the isolated copy when testing existing logins. Do not copy production credentials to a shared test environment.
3. Use a disposable database and separate media storage. Check the actual database URL, media root or bucket, and public origin before starting the copy. Never use your production database or bucket for this procedure.

### Compare the running API before and after the upgrade

For a project with the original API ping route, start the working 0.2.0 application (see the resolver fix below if needed) on the isolated database and run the following command using its configured port. Stop the process before switching dependencies. After migrating, rebuild the application, start it again and repeat the request.

```sh
curl -i http://127.0.0.1:3000/api/v1/ping
```

Expect HTTP 200 and a JSON object with `"ok": true` both times. Then verify a protected record on both versions.

1. Choose a known product in the isolated copy. Record its UUID and name before changing dependencies.
2. With no cookies, request `GET /api/v1/products/{id}` using that UUID. Expect HTTP 401 and no product name.
3. Sign in through `POST /auth/login` with the isolated account and a matching Origin. Keep the session cookie in your HTTP client and repeat the GET. Expect HTTP 200 and the same UUID and name.
4. Keep that session in the client. After the upgrade, repeat step 2 in a separate client with no cookies.
5. Before signing in again, use the original session to request the same product. Expect HTTP 200 and the original UUID and name. Then repeat step 3 in the second client to check fresh login independently. Investigate any unexpected denial or changed record before proceeding.

The CI example uses a disposable superuser. Check your application's normal roles separately.

## Build against matching Fexu source

Build the candidate CLI from the same **recorded commit** as the candidate library. For example, from the Fexu checkout:

```sh
cargo build -p fexu-cli --bin fexu --locked
```

In the copied application’s `Cargo.toml`, replace the published Fexu dependency with a path to the candidate’s `crates/fexu` directory. Preserve the features you already use; for example, keep `admin-ui` in a fullstack application. Use the candidate CLI at `target/debug/fexu` from that checkout for the remaining commands (or `fexu.exe` on Windows), not the old installed CLI.

The published 0.2.0 generator emitted a line in `src/project/mod.rs` that may still need a source edit. If you have not already applied it, propagate the resolver error:

```rust
let database_url = settings.resolved_database_url()?;
```

Compile and test your copied application. Review any direct dependencies and custom integrations against the candidate; the generated-project test does not cover them.

## Review before changing the schema

From the copied application, with the candidate CLI available as `fexu`:

```sh
cargo check --all-targets
fexu upgrade --check
fexu migrate plan
```

Both Fexu checks are read-only. `upgrade --check` can report a nonzero exit code for generated files you changed deliberately. Review the paths and do not treat unrelated errors as expected. Check the migration plan for missing files, checksum drift or unexpected operations. Do not delete, rewrite, reseal or baseline applied migrations to suppress a conflict.

After reviewing the plan and confirming that backup restoration works, run `fexu migrate up` only in the isolated copy. Verify that old records and migration history remain intact. For a fullstack project, test fresh login, an existing session, roles and admin access. Verify your actual upload reads, writes and recovery separately. To roll back a schema change in the rehearsal, restore the matching pre-upgrade data and media before restarting the old binary; replacing only the binary is not a database rollback.

### Check a second migration run

On the isolated API project, run `fexu migrate plan` after the upgrade. If it reports `pending: none` and no drift, save a logical database dump and the checksums of the app migration files. Keep other writers stopped. Run `fexu migrate up` again, then repeat the plan and compare the files and dumps. Ignore random PostgreSQL dump guard tokens when comparing. If the schema, records, migration history or files changed, stop the rehearsal and investigate before proceeding.

## What CI has verified

- [PR #463](https://github.com/Iam-Sanja/fexu-rs/pull/463) verified anonymous denial and a fresh authenticated product read on both versions and both databases.
- [PR #462](https://github.com/Iam-Sanja/fexu-rs/pull/462) verified the ping response before and after the API upgrade and a second migration run on both databases.

- [PR #364](https://github.com/Iam-Sanja/fexu-rs/pull/364) and [PR #365](https://github.com/Iam-Sanja/fexu-rs/pull/365) exercised the published 0.2.0 **API** template on SQLite and PostgreSQL. Read-only planning preserved the fixture, and a new migration retained the original row and migration.
- [PR #262](https://github.com/Iam-Sanja/fexu-rs/pull/262) established the published 0.2.0 **fullstack** CI fixture on both backends. It exercises data, pre-existing admin/auth and session continuity, and is still run alongside the API upgrade.
- The fullstack fixture includes a local text attachment written by 0.2.0 and referenced by a catalog row on each database. The source candidate checks the same attachment after migration, including bytes, metadata and storage owner checks. The fixture does not test the HTTP upload route, image decoding, S3 or adoption into the reserved-media ledger.
- These checks do **not** establish general cross-version media compatibility, every API application’s HTTP behavior, or safe operation in a third-party production setup. Acceptance must be rerun on the final release candidate. See the [release acceptance plan](https://github.com/Iam-Sanja/fexu-rs/blob/main/docs/release-candidate-0.3.md).

## Project timezone compatibility

The development candidate retains the existing civil-time behavior on differences between Chrono-TZ and Jiff. Stored UTC instants are not rewritten. Future timezone rule changes may affect local display and interpretation of newly entered civil times; review scheduled local events before adopting such changes. This rehearsal does not require changing FEXU_TIMEZONE or migrating stored timestamps.

PR #381 passed all 14 retrieved CI jobs, including the signed Ubuntu-only PostgreSQL client setup. Superseded #375, #376, #377 and #379 are closed. The next development slice upgrades AES-GCM to 0.11.1, preserving AES-256-GCM, 96-bit random nonces, user UUID associated data, hexadecimal ciphertext/tag and legacy/v2 nonce formats. The existing OS randomness API supplies the nonce and fails closed on entropy failure; malformed nonce lengths are rejected before decryption. An independent fixed ciphertext fixture checks both stored formats and rejection of invalid user/nonce/ciphertext. No key rotation, database migration or MFA reset is intended. PR #382 passed all 14 retrieved CI jobs; #378 is closed as superseded.

PR #382 passed all 14 retrieved CI jobs, including the fixed AES-GCM wire-format fixture and existing MFA tests. Its test-only CodeQL finding #230 was reviewed and resolved; Dependabot #378 is closed as superseded. No production security exception or key rotation is introduced.

PR #387 passed all 14 CI jobs, including the three authorization material tests. The next development slice adds sealed auth migration 0007_oidc_transactions, preserving migrations 0001–0006 unchanged. The table stores the state hash as primary key, nonce hash, verifier, exact provider binding, anonymous session foreign key with cascading deletion, creation/expiry and expiry index. No raw state or nonce column. This is schema preparation only: insertion, atomic consumption, live session checks, bounded cleanup and network/login integration remain pending. No remote login enabled. CI pending.
