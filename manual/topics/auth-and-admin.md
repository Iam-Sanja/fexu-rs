# Authentication and admin

The fullstack generator enables the server-rendered administration interface and authentication, but does not create a default administrator.

**Password-hashing compatibility:** Published Fexu v0.2.0 uses the RustCrypto `argon2` 0.5 series. Unreleased development source uses `argon2` 0.6 after [PR #257](https://github.com/Iam-Sanja/fexu-rs/pull/257) passed CI. Existing password hashes use the PHC Argon2id encoding, including the salt and work parameters. Migration must preserve verification of hashes created by older releases; never reset existing account passwords or modify stored hashes merely because the dependency changes. The new dependency is not part of the v0.2.0 release tag.

## Create an administrator

After applying migrations:

```sh
fexu migrate plan
fexu migrate up
fexu admin create-user --email admin@example.com --staff --superuser
fexu dev
```

The CLI prompts for a password. Visit the development server's `/admin` route to sign in. Keep `--staff` when an account must access the admin; do not assume `--superuser` alone activates staff status.

## Retry a form draft

When you add an inline row or use a related-record picker, the admin can keep a draft for your current session. Saving the form consumes that draft. A failed transaction leaves it available for correction while it is still valid.

If the connection drops and a second save returns HTTP 409, check the record list before creating a new entry. The first request may have succeeded. Drafts can also expire after 30 minutes or be removed when the session limit is reached. Opening a new form starts a separate operation. For a new record without a draft, the form includes a hidden key. Correct validation errors in the same form to keep it. Submitting that form twice can create only one record while its audit entry remains. Older forms without a key lack this protection.

### Correct a field with the keyboard

After a validation error, press Tab to reach the field link in the error summary. Press Enter to move to that field. Correct the value and check that the selected relation is still present before saving. If you see HTTP 409 after retrying, return to the item list and search for the name you entered. Check the saved values before opening another form.

For example, if you selected a shelf before correcting an item name, search for the corrected name and verify the shelf on the saved record. The [Chromium regression](https://github.com/Iam-Sanja/fexu-rs/blob/main/docs/admin-form-drafts.md#keyboard-retry-in-chromium) exercises this workflow on SQLite and PostgreSQL.

For scripts that create admin records, generate one UUIDv4 per intended record and reuse it in the [Idempotency-Key header](https://github.com/Iam-Sanja/fexu-rs/blob/main/docs/admin-backend.md#retrying-a-create) on retries. Changing the payload does not reset a used key.

## Admin language

In unreleased development source toward v0.3.0, the saved admin language preference (English or German) takes precedence. Without a saved preference, the admin uses the highest-ranked supported entry in the browser's `Accept-Language` header. Regional tags such as `en-US` match their base language; entries with `q=0` are ignored, and ties follow the browser's order.

If the header offers no supported language, the admin falls back to the configured project default, then the configured fallback, then English. The language preference changes the admin interface, not the content stored in your records.

## Widget configuration errors

In unreleased development source toward v0.3.0, widget registration and startup configuration errors are in English regardless of the admin language. For example, a textarea must allow 1 to 4000 characters and show 2 to 24 rows. If handling these errors in code, check `extension.widget` for invalid configuration or `extension.duplicate` for a duplicate widget. This does not change form validation or translate stored content.

## Filter lists by related records (development)

When a project registers a related-record filter, the native model list shows **Present** and **Missing**. For example, a journal can list articles that lack a published French translation. **Missing** includes articles with no translation and articles whose translation has not been published, if the filter checks for published translations. Only related records the current user can read count as present. This filter is opt-in and applies to the model list, not dashboard widgets.

## Roles and permissions

```sh
fexu auth create-role editor
fexu auth grant-permission books.read --role editor
fexu auth grant-permission books.update --role editor
fexu auth assign-role --email editor@example.com --role editor
fexu auth list-users
```

Model-level permissions, route authorization and CSRF are separate concerns. An app route added with `UrlSet` is not automatically protected because it shares the application with the admin.

For login, session expiry and form security, apply the framework's authentication checks to each relevant route. Use the [CLI reference](../reference/cli.md) for all user/role subcommands.

Development source toward 0.3.0 raises the mail transport dependency to lettre 0.11.26 (with email-encoding 0.4.4) in response to RUSTSEC-2026-0665 through RUSTSEC-2026-0669. All 19 checks passed in #353; published 0.2.0 is unchanged. Review the dependency audit before deploying development source.

PR #381 passed all 14 retrieved CI jobs, including the signed Ubuntu-only PostgreSQL client setup. Superseded #375, #376, #377 and #379 are closed. The next development slice upgrades AES-GCM to 0.11.1, preserving AES-256-GCM, 96-bit random nonces, user UUID associated data, hexadecimal ciphertext/tag and legacy/v2 nonce formats. The existing OS randomness API supplies the nonce and fails closed on entropy failure; malformed nonce lengths are rejected before decryption. An independent fixed ciphertext fixture checks both stored formats and rejection of invalid user/nonce/ciphertext. No key rotation, database migration or MFA reset is intended. PR #382 passed all 14 retrieved CI jobs; #378 is closed as superseded.

PR #382 passed all 14 retrieved CI jobs, including the fixed AES-GCM wire-format fixture and existing MFA tests. Its test-only CodeQL finding #230 was reviewed and resolved; Dependabot #378 is closed as superseded. No production security exception or key rotation is introduced.

## Try OpenID Connect

This example requires a development checkout. The published v0.2.0 packages only support local sign-in. Use a separate test database with the current auth migrations and an active local password account. Keep the existing CSRF and MFA keys for that database.

1. Register a **public** authorization-code client with PKCE S256 and the `openid` scope. For an application at `https://app.example.org`, register exactly `https://app.example.org/oidc/callback`. Replace the example hostname with your own.
2. Terminate HTTPS at a trusted proxy on the same host. Forward the public Host unchanged to `127.0.0.1:3100`. Keep the backend private. Disable logging of query strings, redirect headers, cookies and form bodies.
3. Supply `DATABASE_URL`, `FEXU_CSRF_SECRET` and `FEXU_MFA_KEY` through your secret store. Use two independent persistent keys of 64 hexadecimal characters each. Use the actual issuer URL and client ID from your provider. This example reads `OIDC_ISSUER` and `OIDC_CLIENT_ID` itself.
4. Run the example from the repository root.

```sh
export FEXU_ENV=production
export FEXU_COOKIE_SECURE=true
export FEXU_ALLOWED_ORIGINS=https://app.example.org
export OIDC_ISSUER=https://identity.example.org
export OIDC_CLIENT_ID=fexu-example
cargo run --locked -p fexu-auth --example oidc_login
```

Open the public HTTPS address. Choose **Sign in locally**, then **Link an identity**. Verify your local credentials and approve the provider request. Choose **Review identity**. Compare both the issuer and subject with the account you intended to link. Choose **Cancel** if either is unexpected. Otherwise enter your local credentials again, check the confirmation box and choose **Confirm link**. With MFA enabled, use a fresh code at each step.

Return to the home page and **Sign out**. Choose **Sign in with OpenID Connect** and approve the provider request. A matching email alone cannot sign you in. To remove an identity, use **Manage identities** and confirm the unlink with your local credentials.

### Upgrade and rollback

Upgrading does not enable discovery or remote sign-in. Apply the project's regular migrations through auth migration `0010_oidc_link_candidates`. The router adds no migration. Existing applications opt in by merging `fexu_auth::oidc_routes` at the root alongside their existing auth router. It requires production settings, Secure SameSite=Lax cookies and a single canonical HTTPS origin without a trailing slash.

To turn OIDC off, remove the optional router and its startup discovery call, then restart. Keep the password routes, keys and link tables. Check local sign-in. Existing sessions remain valid until expiry or revocation. Signing out of Fexu leaves the provider session independent.

For a rollback check, visit `/oidc` and `/oidc/callback` without any query string. Both should return 404. In a previously signed-in browser, check `/auth/me`, sign out locally and verify that the old session no longer works. Sign back in with the local password and check your linked identities. Keep the cookie namespace unchanged throughout the test.

### Completing the second factor in the development build

The OIDC callback keeps the browser anonymous until the local second factor succeeds. Use the same browser and submit a fresh authenticator code or an unused recovery code within five minutes. The provider token may expire sooner. If the browser session expires or the identity is unlinked, start a new sign-in. Reconnecting the identity does not restore an earlier challenge.

Use the verification form returned by the callback. The password login form cannot complete an OIDC challenge. If you sign out before submitting a recovery code, discard that tab and start again. A form from the revoked session cannot spend the code. A code used successfully cannot be reused.

### Checking the internal login flow

From the repository root, run the signed provider and HTTP tests together.

```sh
cargo test --locked -p fexu-auth --lib sqlite_oidc_signed_login
```

Look for both `sqlite_oidc_signed_login` and `sqlite_oidc_signed_login_http` to pass. The tests use temporary databases, generated keys and an in-memory issuer. The HTTP test pauses a token response until logout completes. It also checks local privileges, session replacement, password-only rollback and single-use recovery. The provider timeout test takes about ten seconds.

The PostgreSQL CI job runs the same two tests against disposable databases. Confirm that `postgres_oidc_signed_login_http` appears in the job log. A real provider and reverse proxy still need separate staging verification.

### Running the Chromium login test

Use Node.js 22, OpenSSL and a Rust toolchain. From the repository root on Linux, run

```sh
(cd tests/browser && npm ci && npx playwright install --with-deps chromium)
cargo test --locked -p fexu-auth --lib -- --ignored --exact remote::provider::login_tests::browser::oidc_browser_login
```

Look for one passed test. The command starts a temporary SQLite database, an Axum fixture and a loopback HTTPS proxy. It uses two reserved test sites and a short-lived certificate for this browser process. No changes to DNS, the system trust store or the application configuration are needed.

Chromium uses the example pages and the optional router. It checks local sign-in, link cancellation and confirmation, logout and linked sign-in. It also checks CSRF and the fixed callback address. A failed second factor preserves the anonymous cookie. A valid recovery code replaces it with a new session.
