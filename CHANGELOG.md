# Changelog

## Unreleased — toward v0.3.0

- Check that the original 0.2.0 API session can still read the seeded product after upgrading on SQLite and PostgreSQL.

- Test anonymous denial and authenticated product reads before and after upgrading a generated 0.2.0 API project on SQLite and PostgreSQL.

- Exercise the generated API ping route before and after the 0.2.0 source upgrade on SQLite and PostgreSQL.

- Check that rerunning migrations after a 0.2.0 API project upgrade preserves the schema, rows, migration history and catalog migration files on SQLite and PostgreSQL.

- Use `Referrer-Policy: same-origin` on admin model forms when session cookies are configured without Secure. Test native login, wrong-port rejection and saving across an isolated HTTP bridge with Chromium. The Caddy HTTPS test still requires Secure cookies.

- Test authenticated writes with proxy trust enabled and disabled. Host and forwarding headers cannot grant a browser origin, override an explicit Origin through Referer or replace CSRF validation.

- Exercise native admin login and category creation through the Compose HTTPS proxy in Chromium. Verify Secure and HttpOnly session flags, reject a different origin port and check the resulting row count in PostgreSQL.

- Run the Chromium admin relation suite on disposable PostgreSQL 16 as well as SQLite. Verify the saved item and shelf in PostgreSQL after retrying a create.
- Test keyboard recovery in Chromium after a validation error and a withheld redirect. A repeated save must leave one item in the admin list.
- Protect new admin model forms against duplicate creates and accept an optional `Idempotency-Key` on the admin JSON create endpoint. Reusing the key for the same actor and model returns 409 while the audit entry exists. Keyed creates require audit update access.
- Consume an admin form draft in the same transaction as the model and inline writes. A rollback preserves the draft. Reusing the same draft after commit returns HTTP 409.
- Exercise an interrupted Myshop admin order in disposable Docker CI. Wait for a blocked line insert, kill the app, verify rollback and confirm a single resubmission survives database recovery with both line items.
- Rehearse a paired PostgreSQL and local media restore in disposable Compose CI. Verify a damaged archive is rejected, source and destination file hashes match and the restored app enforces private downloads over HTTPS.
- Exercise a real worker outage in disposable Compose CI. Check the four-minute heartbeat expiry, independent web readiness, processing of a waiting job after restart and cleanup on SIGTERM.
- Add optional worker polling evidence to `fexu check --deploy`. Set `FEXU_WORKER_HEARTBEAT_DIR` on both processes to require a recent completed poll from the selected pool.
- Keep `fexu check --deploy` read-only by omitting Cargo and `schema_command`. Read a prepared snapshot from `FEXU_SCHEMA_FILE`. Warn when a configured model comparison is skipped. Use the same debug override as the application. Plain `fexu check` retains compilation and schema discovery.
- [#448](https://github.com/Iam-Sanja/fexu-rs/pull/448) closed #85 after the HTTP session tests passed on SQLite and PostgreSQL. Real-provider staging remains under #94.

- Auth/OIDC: add internal, reauthenticated, owner-bound unlink with last-login protection and shared SQLite/PostgreSQL contract tests; no public routes, passwordless accounts or remote sign-in enabled. PR #426 passed CI, security and documentation checks and is merged into main.
- Auth/OIDC: add internal bounded owner-only identity listing with live-session checks and shared backend contract tests; no public route enabled in that slice. PR #428 merged after CI.
- OIDC management HTTP slice (unreleased, PR #429 merged after successful CI): `GET /auth/oidc/links` accepts an optional exclusive UUID `after` cursor and returns JSON `links` (id, issuer, subject) and `next`. `POST /auth/oidc/unlink` accepts JSON `link_id`, `proof`, `confirmed` and the existing CSRF header; success is HTTP 204. Both require a local browser session and return no-store responses from the handlers. Unlink retains single-use reauthentication, ownership and last-login protection. Remote login, HTML rendering and complete mock/browser acceptance remain pending.
- HTTP regression coverage (PR #430 merged after successful CI): shared SQLite/PostgreSQL tests check separate owner and foreign-account listing responses and reject malformed UUID pagination cursors with HTTP 400.
- Read-only OIDC identity HTML page (unreleased, PR #436 merged after successful CI): `GET /auth/oidc/identities` uses the existing owner-bound live-session listing and optional UUID cursor. Issuer and subject are HTML-escaped; successful pages use no-store and a restrictive Content Security Policy. HTML unlink forms, remote login/MFA and complete browser acceptance remain pending.
- HTML HTTP contract tests (PR #437 merged after successful CI): shared SQLite/PostgreSQL tests exercise the mounted identity page, account isolation, unauthenticated rejection, no-store and Content Security Policy headers.
- HTML unlink forms (unreleased, PR #438 merged after successful CI): the identity page posts to `/auth/oidc/identities/unlink` with session CSRF, password, optional TOTP and explicit confirmation. The handler uses existing reauthentication and owner-bound last-login protection, then redirects to the listing on success. CSP restricts form submission to the same origin. Shared backend tests reject missing CSRF and absent affirmative confirmation; positive browser acceptance and remote login/MFA remain pending.
- HTML unlink HTTP acceptance (PR #439 merged after successful CI): shared SQLite/PostgreSQL tests submit valid password and CSRF form data, reject foreign link removal, verify HTTP 303 redirect and no-store, and confirm persisted removal of only the owned identity. Real browser and remote login/MFA acceptance remain pending.
- Reauthentication grants now issue nonce-bound v3 proofs to prevent same-second collisions; existing v1/v2 proofs remain verifiable until expiry. Single-use enforcement and the five-minute lifetime remain unchanged (PR #439 merged after successful CI).

- The private OIDC callback resolves an active user by issuer and subject and checks the live anonymous browser (#440–442). Confirmed TOTP accounts receive a browser-bound, expiring challenge without a user session [in #443](https://github.com/Iam-Sanja/fexu-rs/pull/443).
- [PR #444](https://github.com/Iam-Sanja/fexu-rs/pull/444) completed private OIDC MFA with TOTP or a single-use recovery code. A successful transaction verifies the original browser and identity link before rotating the session.
- Exercise discovery, authorization-code exchange, key rotation, local linking, session issuance and MFA against a task-local HTTP issuer on SQLite and PostgreSQL ([#445](https://github.com/Iam-Sanja/fexu-rs/pull/445)).
- [#446](https://github.com/Iam-Sanja/fexu-rs/pull/446) closed #174 with Chromium checks across two HTTPS sites for CSRF, fixed redirects, MFA cookies and replay.
- Add `fexu_auth::oidc_routes` for explicit OIDC sign-in and reviewed linking. `RemoteProtocol::Oidc.is_implemented()` now reports support. Default routes and migrations are unchanged. Exercise the [example](crates/fexu-auth/examples/oidc_login.rs) pages in Chromium, including cancellation, confirmation and logout.
- Test the mounted OIDC routes on SQLite and PostgreSQL. Hold a signed token response across logout, reject replay and privilege claims, check one-time recovery, then verify password access after disabling the router. No runtime or schema change.

- Auth/OIDC: add internal actor/provider-bound identity preview and atomic cancellation of durable linking candidates, with SQLite/PostgreSQL replay and cancel/confirm race tests; no public routes or remote login enabled. PR #425 passed all 15 jobs.

- Auth/OIDC: persist verified linking candidates with opaque one-time confirmation handles (`0010_oidc_link_candidates`), short expiry, exact provider and live actor binding, atomic consumption and SQLite/PostgreSQL contract coverage; no public routes or remote login enabled. PR #423 and #424 passed all 15 jobs.

- Add internal explicit OIDC link confirmation and atomic conflict-refusing link persistence with live actor, proof and expiry checks.

- Compose typed authenticated OIDC linking token exchange and signed claims validation with post-exchange live browser binding checks; no link write or session issuance.

- Add private authenticated OIDC browser start and separate single-use linking callback preflight; reject anonymous or foreign session state.

- Persist and atomically consume authenticated OIDC linking transactions with live session ownership checks.

- Add a sealed separate schema for authenticated OIDC linking transactions.

- Prepare distinct authenticated OIDC linking transaction material with local reauthentication.

- Delete OIDC account links atomically when a local account is closed.

- Resolve private OIDC account links by exact issuer and subject for active local users only.

- Add the sealed private OIDC account-link schema without email-based identity lookup.

- Exercise composed private OIDC provider validation with real signed tokens and negative claims regressions.

- Compose private OIDC discovery, authorization, exchange and claims validation with a serialized provider JWKS cache.

- Retrieve private OIDC discovery metadata from the configured issuer over bounded verified HTTPS.

- Admit bounded private OIDC discovery metadata with exact issuer and restricted endpoint provenance.

- Bound the private OIDC JWKS cache lifetime and unknown-key refresh attempts.

- Retrieve private OIDC JWKS over the bounded verified HTTPS transport.

- Validate private OIDC signature-verified claims against the consumed authorization transaction.

- Verify private OIDC RS256 and ES256 signatures before identity claims are interpreted.

- Add opt-in native admin related-record presence filters with scoped child visibility (#405).

- Admit bounded OIDC JWKS documents and select compatible public verification keys by exact kid.

- Add opt-in Admin list filters for the presence or absence of readable related records.

- Add strict private OIDC compact JWS framing and protected-header admission before signature verification.

- Test the composed private OIDC TLS and HTTP token transport without external networking.

- Add a bounded private OIDC HTTP token exchange over verified TLS.

- Exercise private OIDC TLS certificate trust and hostname rejection using an in-memory test server.

- Add private OIDC TLS handshakes with public trust roots and original endpoint identity verification.

- Establish private OIDC TCP connections only to validated socket addresses under a shared deadline.

- Resolve private OIDC connection plans with a bounded timeout and fail-closed address admission.

- Bind private OIDC HTTPS endpoint plans to validated socket addresses before future transport.

- Add a conservative private OIDC provider IP-address admission policy for future pinned transport.

- Add bounded private OIDC token response parsing without retaining access or refresh tokens.

- Prepare private public-client OIDC token request forms from consumed callback input, without network access.

- Add strict private OIDC callback query decoding and an early CI Rustfmt gate.

- Add private OIDC callback preflight with cookie-bound atomic state consumption.

- Add private OIDC authorization start with existing cookie/CSRF guard and persisted S256 redirect material.

- Add bounded private OIDC transaction expiry cleanup on SQLite and PostgreSQL.

- Add private atomic OIDC transaction consumption and session-bound persistence on SQLite and PostgreSQL.

- Add sealed auth migration 0007_oidc_transactions for future OIDC state persistence.

- Add private OIDC authorization material and pending transaction binding.

- Add private OIDC deployment-pinned provider configuration validation without enabling external login.

- Begin private OIDC PKCE S256 primitives without enabling remote login; close scoped worker acceptance after cross-backend process tests.

- Extend the existing Unix worker subprocess crash/recovery and SIGTERM contract to disposable PostgreSQL in required CI.

- Round fractional worker timeouts up for lease sizing and exercise cooperative shutdown on both databases.

- Migrate AES-GCM to 0.11.1 while preserving stored MFA formats and rejecting malformed nonce lengths.

- Refresh the SHA-pinned Rust toolchain action and locked clap, ctrlc and rustls patch releases; retain AES-GCM 0.10 pending compatibility migration.

- Freeze validated job handler timeouts at registration so lease sizing and execution share one bounded value.

- Avoid unnecessary cron timezone resolution, preserve earlier-fold ordering and reject out-of-range UTC results.

- Record actual timezone migration differences and verify Jiff self-round-trips before adopting changed timezone rules.

- Bound PostgreSQL 17/18 fixture image download retries without retrying database tests; record Jiff compatibility inventory evidence.

- Expose the locked Jiff compatibility inventory in Linux CI and report independent parsing and display differences before timezone dependency removal.

- Inventory legacy timezone names and sampled historical/future conversion compatibility before removing the direct chrono-tz dependency.

- Add guarded Jiff runtime civil-time display and fold resolution, retaining the legacy output on differences and unsupported inputs.

- Add independent reverse civil-time display and fold round-trip regression coverage for the Jiff migration.

- Extend published 0.2.0 fullstack upgrade checks to a locally stored catalog attachment on SQLite and PostgreSQL, including retained ownership, metadata and bytes.

- Extend clean-room API-template upgrade coverage from published 0.2.0 to PostgreSQL, checking read-only planning and retaining data and migration history.
- Update the GitHub Security policy with the private reporting route and distinguish published 0.2.0 from unreleased development.

- Add a clean-room API-template SQLite upgrade check from published 0.2.0, verifying read-only planning and preservation of data and migration files.

- Prototype opt-in record-title translation storage and fallback in the Board example for the v0.4.0 roadmap; no runtime or admin behavior changes for existing apps.

- Honor weighted browser language preferences on built-in HTML project pages, CRUD forms and application errors while retaining their existing fallbacks.

- Report native admin widget configuration errors in English without changing error codes or form validation.

- Honor weighted browser language preferences in the native admin when no saved preference exists, including excluding `q=0` entries.

- Promote Jiff to a runtime dependency for guarded civil-time resolution; preserve Chrono results on divergence and cover pre-epoch fractional seconds.

- Update the optional Redis client to 1.8.4, CLI notify to 9.0.0 and CI setup-node action to 7.2.0 (Node 22 unchanged).

- Add a test-only Jiff civil-time parity matrix as preparation for maintained timezone handling.

- Replace yanked serde, serde_core and serde_derive 1.0.229 with 1.0.230 and raise the workspace serde floor.

- Raise lettre to 0.11.26 and lock email-encoding 0.4.4 for RUSTSEC-2026-0665 through RUSTSEC-2026-0669.

- Verify persisted ledger destination before unresolved upload inspection, recovery, local/S3 discard and legacy quota adoption.

- Enforce persisted ledger destination binding before cleanup, batch cleanup, local quota release and S3 fencing/release.

- Add explicit persistent ledger destination binding, with reserved staging and commit checks before enrollment or model writes.

- Reject reserved staged commits to a different configured local root or S3 endpoint/bucket before the model transaction.

- Wait for the exact uploaded GitHub Pages artifact to become visible before deploying the development manual, with bounded retries and explicit failure.

- Add an optional checked reserved media owner column and verify row owner against media bindings inside explicit admin transactions.

- Verify configured reserved media bindings against actual row UUIDs before update/delete and after create/update.

- Reject incomplete or undeclared media field sets in configured reserved admin adapters before staging or deletion.

- Honor the native write gate when rendering related-table and inline creation links.

- Hide relation-popup add, change and delete controls for reserved-media targets while preserving read links.

- Hide the native model-list create link for reserved-media models using the existing write gate.

- Replace yanked `sha2` 0.11.2 and `pin-project-lite` 0.2.17 with non-yanked 0.11.3 and 0.2.19 respectively.

- Raise the workspace `serde_json` minimum and lockfile to 1.0.157 for RUSTSEC-2026-0649, RUSTSEC-2026-0650 and RUSTSEC-2026-0659.

- Hide native list editing for reserved-media models while retaining the server-side write guard.

- Add checked reserved media UUID declarations that disable ordinary native admin model writes pending lifecycle-aware routes.
- Extend opt-in reserved admin media writes with transactional create and delete adapters, including audit rollback and detached cleanup admission.
- Add opt-in reserved media updates for custom admin handlers, with scoped row locking, admin field checks and transactional audit.
- Add derived multipart binding with trusted media definitions and strict part and clear-control validation.
- Add explicit derived model form media allowlists and combined scalar/media validation before reserved staging.
- Add scoped transactional generated-model deletion with exact previous media binding checks, reference detachment and opt-in cleanup admission.
- Add transactional generated-model media creation with previous-binding rejection and verification of the created row's media bindings.
- Add a scoped generated-model media update adapter with row locking, stale binding rejection and post-update binding verification.
- Add opt-in transactional reserved media form saves with explicit detached-media policy and preserved recovery candidates.
- Extend the S3 writer process termination contract to disposable PostgreSQL databases with mandatory combined S3 CI execution.
- Exercise actual S3 writer termination after acknowledged remote publication but before ledger confirmation, with explicit recovery and permanent discard paths.
- Extend the local writer subprocess termination drill to disposable PostgreSQL databases with mandatory PostgreSQL CI execution.
- Exercise actual local writer subprocess termination after partial publication, durable discard recovery, permanent fencing and once-only quota release.
- Extend the isolated S3 restore fixture to real PostgreSQL custom-format dump and transactional restore, with mandatory combined CI execution.
- Exercise offline SQLite and current S3 object-envelope recovery in separate disposable TLS MinIO buckets, including permanent discard markers and once-only quota release.
- Extend the offline media recovery fixture to disposable PostgreSQL databases using real pg_dump and transactional pg_restore, with mandatory PostgreSQL CI execution.
- Exercise offline SQLite and local media namespace restoration, including live data, retired IDs, permanent writer fences and once-only quota release.
- Document the operator-guided legacy quota migration procedure and exercise resumable adoption, quota exhaustion, resizing and unchanged file contents in the shared database contract.
- Add bounded owner-scoped discovery of referenced legacy quota adoption candidates without changing storage or accounting.
- Add explicit adoption of verified, retained, referenced legacy media into logical quota accounting with atomic admission and no fabricated upload intent.
- Add explicit journaling of independently verified historical quota reservations without changing owner counters.
- Add read-only owner quota auditing of reservation counters, active and released charge journals, and historical enrollment gaps without changing accounting.
- Add atomic resizing of existing logical owner quotas without changing reservations; reject limits below current usage and absent budgets.
- Add explicit permanent fencing of already abandoned S3 media, including IDs with existing cleanup receipts; keep quota release separate from marker publication.
- Add explicit S3 quota release after operator-established settlement and verification of a permanent discard marker; missing markers fail closed even with a cleanup receipt.
- Add bounded opt-in local quota cleanup jobs that resume unreleased journals even after durable cleanup receipts; dedicated local namespace required.
- Add opt-in local abandoned-ID quota cleanup with permanent writer fencing, residue reconciliation even after an existing receipt, and once-only logical release.
- Journal reserved-upload quota charges per ID and permit explicit once-only release after settled cleanup and durable receipt; older unjournaled charges remain conservative.

- Add persistent per-owner reserved-upload admission budgets with atomic file and byte counters; conservative reservations are not released by cleanup yet.

- Add opt-in detached-media cleanup policy to reserved model saves, preserving default retention and transactional rollback.

- Add explicit transactional cleanup admission for previously committed media with zero remaining references, preserving shared references and rollback safety.

- Integrate bounded abandoned-upload cleanup into explicitly registered persistent jobs and recurring schedules, with trusted worker-bound storage and retryable failures.

- Add bounded resumable abandoned-upload cleanup worker batches with continuation and page-query error reporting.

- Add explicit offline recovery of settled local writer slots with durable discard requests, converting empty slots to permanent markers without unlinking them.

- Add exclusive local writer slots and durable local discard requests; never automatically steal an occupied slot.

- Add ledger-gated targeted local residue reconciliation for settled abandoned uploads, including IDs with prior backend cleanup receipts.

- Add irreversible ledger-backed S3 discard requests and permanent conditional-write fence markers to block delayed uploads without deleting the marker.

- Journal original upload size, SHA-256, deadline and sanitized filename before reserved storage writes; reject recovery of mismatched or unjournaled data.

- Add bounded unresolved-upload discovery, non-destructive integrity inspection and explicit settled-upload recovery without timeout-based deletion.

- Persist backend cleanup receipts for abandoned-upload pages, exclude recorded results from subsequent discovery, and retry interrupted cleanup without reusing retired IDs.

- Add bounded cleanup pages for explicitly abandoned tracked uploads, with per-ID results and protection of active, staged, committed and legacy IDs.

- Track reserved uploads durably from in-flight write to staged, committed or explicitly abandoned; block reference-aware retirement while uploads remain active or staged.

- Connect pre-enrolled media staging to the model transaction through a dedicated wrapper that prevents legacy direct deletion and preserves rollback candidates.

- Add opt-in pre-enrolled upload IDs and collision-rejecting local and S3 writes; failed attempts remain discoverable after durable enrollment. Local publication now requires hard-link support.

- Add bounded keyset discovery of enrolled zero-reference media and explicit irreversible retirement before abandoned-file deletion. Unknown and referenced IDs remain protected; no automatic eligibility or sweep is enabled.

- Add an explicit reference-aware staged media commit with transactional model callback, fresh-ID enrollment and pre-commit retention. Old files are never directly deleted; ambiguous failures preserve candidates for recovery.

- Add an opt-in SQLite/PostgreSQL media reference ledger with transactional reference counts and irreversible retirement before remote cleanup; model integration and CI acceptance remain open.

- Harden the published fullstack upgrade fixtures against session tokens beginning with hyphens. Preserve the exact original cookie using the argument separator and exercise deterministic parser regression cases before the SQLite and PostgreSQL upgrade drills.

- Add explicit reference-aware expiry reconciliation with caller-provided exclusion guards and fail-closed reference decisions; no automatic scan or default database lock adapter. New tests pending CI.

- Add deterministic S3 stale ETag and interrupted tombstone recovery tests against TLS MinIO; #274 passed all 14 checks. No automatic sweep or new public API.

- Add targeted S3 expiry reconciliation using conditional tombstones and retryable physical removal; callers must independently exclude database references. PR #273 passed all 14 checks.

- Add isolated S3 retain/delete race and persistent-container restart regression coverage; PR #272 passed all workflows. Automatic remote cleanup and backup/restore remain separate.

- Add an optional S3 storage client with atomic single-object metadata and bytes, conditional creation/retention, bounded reads, SHA-256 verification and HTTPS-only direct transport. PR #271 passed isolated TLS MinIO CI and dependency verification; remote quotas, cleanup and restore are follow-up work.

- Harden the backend-neutral media lifecycle: reject unsupported staging deadlines, defer old-file deletion after failed retention, share file validation and metadata construction, and reject unsafe S3 endpoint/bucket configuration. The optional S3 network client was added in #271.

- Reuse a multiplexed Redis connection across cache clones; reconnect on a later operation after failure without automatically replaying commands. Add concurrent connection-count, real restart and TLS trust acceptance tests.
- Add an opt-in standalone Redis typed cache backend with bounded TTL and value size, namespace generation invalidation, atomic publication fences and redacted connection errors. The local cache remains the default. The initial Redis shared/outage CI and dependency lock verification passed in #268.

- Run bounded concurrent handler futures on PostgreSQL while keeping SQLite serial; drain active claim batches on shutdown or error. Add a real Unix subprocess crash/restart/SIGTERM regression and PostgreSQL overlap acceptance.

- Enforce the configured attempt budget when reclaiming jobs after worker crashes; exhausted eligible jobs become dead letters without an extra delivery. Stop standalone workers gracefully on Unix SIGTERM as well as Ctrl+C.

- Harden deployment checks for exact HTTPS origin syntax, independent CSRF/MFA keys, canonical proxy IPs and missing databases. Standard access logging uses matched route templates or an unmatched marker instead of raw paths; duplicate inbound request IDs are ignored. Verify structured log redaction in Docker CI.

- Make the disposable Myshop image use explicit runtime static/media paths, include the migration CLI and application migrations, require the separate MFA key, persist media and the local TLS CA, and separate the proxy and database networks. Add Docker CI for HTTPS, recovery and real PostgreSQL backup/restore.

- Restrict the disposable backup/restore rehearsal to distinct local PostgreSQL test database names, explicit loopback TCP endpoints and no connection overrides; restore atomically and cover the URL policy with mock-client tests.

- Correct registry-generated API and fullstack database URL error propagation while retaining the published 0.2.0 dependency pin. Add published 0.2.0 fullstack upgrade CI on disposable SQLite and PostgreSQL, with the explicit one-line repair of the historical generated source before baseline compilation. Retain the 0.1.2 regressions.

- Coordinate all 16 framework crate versions and internal requirements at `0.3.0-dev.1` for source development; the seven unpublished examples inherit the workspace version. Default registry scaffolding remains pinned to published 0.2.0; use `--fexu-path` for development. No prerelease package or tag is published.

- Dependency modernization: GitHub Actions `setup-python` 7.1.0 was merged in PR #237.
- Merged `rusqlite` 0.42.0 to 0.43.0 in #256.
- Merged Argon2 0.5.3 to 0.6.0 in #257, preserving existing hash verification.
- Merged SQLx core and PostgreSQL 0.8.6 to 0.9.1 in #258.
- Merged SeaQuery 0.32.7 to 1.0.2 in #259, including expression traits, value binding, model macros, migrations and regression tests. All nine reviewed PR checks passed. Dependabot #239 is superseded.
- Future dependency upgrades, documentation and all 16 crate versions are reviewed together. v0.3.0 has not been released.

## 0.2.0 — published 2026-11-23

- [v0.2.0](https://github.com/Iam-Sanja/fexu-rs/releases/tag/v0.2.0) published all 16 Fexu crates to crates.io.
- Release CI and preflight validated commit `b37918a26e04a4fbd32f98b65c8a0f18f1069dfc`.
- Older headings marked `Unreleased` below this entry describe historical changes shipped before 0.2.0, not post-release development.

### 0.2.0 coordinated workspace versions

- All **16** publishable crates and every internal path dependency requirement are `0.2.0`. Examples stay `publish = false`.
- `fexu new` writes `fexu = "=0.2.0"` unless `--fexu-path` is set. The fullstack template keeps `features = ["admin-ui"]` on that registry dependency.
- `scripts/publish-workspace.py --version 0.2.0 --plan` validates publish order without uploading; the authorized release publishing workflow completed successfully.

## Unreleased — English-first diagnostics

- Replace German-only runtime diagnostics in cron and job handling, SQLite migration operations, route/app validation, admin extension errors and unsupported-backend paths with English defaults; keep explicit German locale branches and translated catalogs intact.
- Generated development servers announce `Fexu listening at http://...` in English. The CLI generator test checks the new output. Password-reset pages now include an English not-found title and an English unconfigured-auth fallback.

## Unreleased — MyShop contact language

- The MyShop contact and thank-you pages use English with an explicit English browser language and otherwise retain the previous German default. The new `render_page_in` supports the appropriate HTML document language while the existing `render_page` API remains backward compatible.
- HTTP tests assert both language variants and keep existing CSRF fixtures unchanged.

## Unreleased — example localization

- Board HTML CRUD pages expose English and German titles and links in the request's form-validation locale. Desk stock rendering supports an explicit locale with English fallback.
- Board HTTP acceptance and Desk component tests cover localization and escaping. This does not translate database content or arbitrary model labels.

## Unreleased — forms acceptance

- A board note uses `permissions = "notes"`, so the HTML form and the JSON route share one permission check.
- A posted name that is not an editable field stays in the form summary with its localized error.
- An HTML form keeps a repository `validation.url` error instead of rewriting it.

## Unreleased — admin relation acceptance

- `examples/admin-browser` seeds a loopback staff account, scoped shelves, a unique desk, paged tags and a project inline for `tests/browser/admin-relations.spec.js`. The password comes from `FEXU_BROWSER_ADMIN_PASSWORD`. The counts 0, 1, 100 and 1000 stay on the existing SQLite and PostgreSQL lookup tests.

## Unreleased — admin relation picker and paged membership

- The native foreign-key picker and the record select call `lookup_page`, so search, page size and the visible total stay inside the caller's query scope. A one-to-one column is marked on the select.
- Many-to-many checkboxes render one page of at most 100 rows. Search and paging redisplay the form without writing. Ids outside that page stay selected, and only ids that were shown can be cleared.
- `query_scoped_ids` resolves membership visibility in batches of 100. Object-policy models still check each returned row.

## Unreleased — forms finalization

- Model `format = "url"` uses `check_url` and `is_http_url`. Form binding, repository writes and admin HTML posts share `validation.url`.
- `bind_posted_contracts` checks the values present on an admin HTML post with `apply_bounds` and `apply_contracts` before the repository write. Omitted keys stay on that write.
- Standalone `#[form(disabled)]` and `#[form(readonly)]` reject a forged post with `validation.readonly` and render no successful control.
- `examples/board` adds `NoteStampForm` and a required `MediaField` cover next to the existing note, project and task forms.

## Unreleased — form widgets and validation

- `#[derive(FexuForm)]` applies the model `field_contracts` during `from_submit`, `from_submit_in` and `from_submit_in_zone`. HTML and JSON therefore share `min_length`, `max_length` and `format`.
- Widgets cover decimal, date, time, datetime-local, radio, checkbox groups, hidden and readonly controls. `Widget::Custom` has to escape request text; unescaped request text is not emitted.
- `render_configured` keeps field order, prefixes, classes, overrides and escaped form or field templates. `render_form` keeps its previous signature. `constraint_errors` maps a known unique or foreign-key failure without copying the database message.

## Unreleased — form media fields and admin image adapter

- `MediaField`, `bind_media`, `read_media_parts`, `render_media_field` and `finish_media` let an application form require, replace, clear or keep a file without writing it before validation. `finish_media` stages, runs the database future, then aborts or commits storage. Those two steps are not one transaction.
- Admin record images stay in `_fexu_record_files`. PNG and JPEG uploads use the same field checks before the record transaction. GIF, WebP and ICO stay signature checks. A clear checkbox removes the blob only inside that transaction. CSRF and the private image response are unchanged.

## Unreleased — relation fields and formsets

- `bind_relation` accepts a foreign key, a one-to-one id, or many-to-many ids only from the caller's allowed set. Missing and out-of-scope ids stay distinct. Widgets render at most 100 options.
- `bind_model_formset` and `bind_inline_formset` extend the existing formset names with delete, order, minimum size, and a server-owned parent id. `examples/board` saves a project and its tasks in one transaction.

## Unreleased — file and image field lifecycle

- `lettre` 0.11.24 closes the SMTP advisories RUSTSEC-2026-0560 through RUSTSEC-2026-0565. The mail API is unchanged.
- `prepare_media` validates a file or image field without writing. PNG bytes are inflated under a pixel limit. JPEG bytes stay a container check, and that result is not reported as a pixel decode. A staged file expires unless `commit` runs after the database transaction. `abort` deletes only the new ids, so a validation or database failure leaves the previous file in place.
- Signed download lifetimes requested through `sign_download_for` are at most 15 minutes. S3 remains a checked configuration without a network client. Admin record images stay in the database and send `Content-Security-Policy: default-src 'none'`.

## Unreleased — custom forms and model forms

- `#[derive(FexuForm)]` accepts a standalone struct or `#[form(model = Type)]`. The struct fields are the allow-list. Two structs can bind different subsets of one model. `examples/board` publishes and revises `Note` that way and leaves `owner_id` to the caller.
- Repeated keys stay `validation.duplicate` unless the name is passed to `parse_urlencoded_multi` or `parse_json_multi`. `Vec<String>` is the repeated field type. `FormContext` flags change `readonly_unless` and `required_when`. `push_form` records a form-level code.
- Formset transactions, upload storage and wizards are unchanged. The form crate still does not authenticate `csrf_token`.
- `from_submit` still requires a canonical UTC instant for a `DateTime` column. `from_submit_in_zone` converts civil time only when the caller passes a `ProjectTimeZone`, then stores `canonical_utc`.

## Unreleased — timezone-aware form datetimes

- `FEXU_TIMEZONE` unset keeps zone-free `datetime-local` values as UTC. An exact IANA name such as `Europe/Berlin` converts civil time to a UTC instant. Spring gaps and autumn overlaps return `validation.datetime_gap` and `validation.datetime_ambiguous`; the overlap needs `{field}__fold=earlier` or `later`. `NaiveDate` and job schedules are unchanged (#142).

## Unreleased — safe schema evolution

- Explicit `rename_column` and `rename_table` remain the only rename path. A removed name plus a new name is not guessed, and a rename that leaves more than one name changed is rejected. A rename whose old and new names are equal is rejected before any file or statement is written. Identifiers are checked again before SQL, and a rejected name that is not a plain identifier is not copied into the error.
- Boolean default changes, default removal, secondary indexes, and unique indexes keep existing rows. A unique index over duplicate values rolls back and writes no history row. Unsupported type changes stay refused. Destructive drops still require `--allow-destructive`.
- After a SQLite rebuild commits, a failed `PRAGMA foreign_keys = ON` does not roll the migration back. The error states that the history row was saved, and the connection is closed instead of being reused with enforcement off.

## Unreleased — Docker bind, proxy headers and database role

- `fexu check --deploy` reads `BIND_ADDRESS`. `0.0.0.0` and `::` stay errors until `server.allow_wildcard_bind` or `FEXU_ALLOW_WILDCARD_BIND=true`. The explicit case is not an allowed origin. `FEXU_TRUST_PROXY=1` with only `*` remains an error.
- `Host`, `Forwarded`, `X-Forwarded-Host` and `X-Forwarded-Proto` are still not origins. An `http` origin is rejected when the `Secure` cookie flag is on. A missing or wrong CSRF token stays rejected.
- `deploy/compose.yaml` sets the wildcard opt-in, keeps PostgreSQL unpublished, and connects the app as `fexu_app`. The first database start creates that `NOSUPERUSER` role. Migrations stay on the owner role. `deploy/nginx-proxy-manager.example.conf` shows the proxy headers and does not start NPM.

## 0.1.2 — synchronized workspace version

- All 16 publishable crates and their internal path dependencies are `0.1.2`. Examples stay unpublished. `0.1.0` and `fexu-cli` `0.1.1` remain the versions already on crates.io.
- `fexu new` writes `fexu = "=0.1.2"` unless `--fexu-path` is set. The fullstack template keeps `features = ["admin-ui"]` on that registry dependency.
- The publish planner skips a version that is already in the crates.io index and waits until a new upload is visible before the next crate. Trusted-publishing tokens still expire after 30 minutes. This entry is not a crates.io publication.

## Unreleased — framework benchmark baseline

- `examples/bench-baseline` measures one authenticated SQLite workload through the existing HTTP API: relations, keyset pages, writes and 401, 404 and 422 responses. `scripts/benchmark-baseline.ps1` and `scripts/benchmark-baseline.sh` record the host, the incremental release build and three fresh runs. Runique, Cot, Loco and PostgreSQL are listed as not measured. See `docs/benchmarks.md`.
- The bench user password is drawn from `getrandom` for that process only. Result files and error text do not include it.

## Unreleased — API contract pagination

- Generated list routes keep the keyset page of at most 100 rows and return `has_more` with `next` instead of dropping the rest. `limit` outside 1..=100 is 422. Filters and sorts stay on the readable admin allow-list.
- OpenAPI update schemas allow JSON `null` only for nullable columns. Object schemas include an example. `fexu::openapi::matches_schema` checks a JSON value against that document.
- Model, auth, documentation and view problem responses use `Content-Type: application/problem+json`. Admin and storage JSON errors stay `application/json`.
- `ModelRepository::list` and offset `page` still report `truncated` at 100 rows. Changing that repository cap is left to the query work in #144.

## Unreleased — selectable HTML CRUD parts

- `crud_urls_for` mounts a chosen subset of list, detail, create, update and delete. `crud_urls` and `crud_urls_with` still mount all five. An omitted part has no route, and its template link stays empty (#89).

## Unreleased — admin view queries and local flash redirects

- A custom admin page reads checked GET parameters from `ViewRequest.query`. Invalid parameters answer 422. `ViewHandler` returns `ViewOutcome`: a page, a 303 to a canonical `/admin` path, 404, 409 or 422. External and off-admin targets do not set `Location`. Staff, permission and CSRF checks still run before the handler (#146).
- `redirect_with_flash` stores a session flash only after the existing local-path check. A rejected target or message does not write a row and does not redirect. `take_flashes` still consumes each message once (#89).

## Unreleased — development CSRF keys

- `AuthConfig::development` draws a new 32-byte CSRF key on every call. `try_from_env` still loads `FEXU_CSRF_SECRET` or `.fexu/csrf.key`. Token and HMAC formats are unchanged. Debug output keeps both secrets redacted.

## Unreleased — contract suite

- `examples/contract` runs the same admin-login contract on SQLite and, when `DATABASE_URL` is set, on one disposable PostgreSQL database. The PostgreSQL CI job names `postgres_fixture_parallel_create_isolate_and_cleanup` and `postgres_contract_login_matches_sqlite` exactly and fails unless each reports one pass. `tests/browser/login-form.spec.js` submits the myshop login form from a fresh profile. That database has no auth tables, so the response is the `403` error page and not the `401` login form. No session cookie is set.
- No PostgreSQL server was listening on the workstation that added this suite, so those ignored tests were not executed locally. The suite does not generate a project, open TLS, bind a LAN address, or start Docker.

## Unreleased — parallel PostgreSQL fixtures

- Disposable PostgreSQL fixtures clone `template0` and keep administrative sessions off `template0` and `template1`. Concurrent `STRATEGY FILE_COPY` is not used; those copies stalled on Windows PostgreSQL 18. `drop_database` still drops only `fexu_test_` plus 32 hexadecimal characters, and only when the current role owns that database (#117).

## Unreleased — configured database target

- CLI migrations, status, plan, check, doctor, auth, fixtures, and workers use the same database as the generated runtime: `--database-url`, then `DATABASE_URL`, then `database.url`, then the documented SQLite default only when no project file is available. Empty and unsupported values fail instead of selecting another database. Relative SQLite paths in `fexu.toml` are resolved from the project root. The chosen target is printed redacted (#141).

## Unreleased — read-only migration plan

- `migrate plan` reports missing-app, self-dependency, and cycle errors for declared apps without writing migration files. It also reports pending IDs and live drift for the embedded auth and job snapshots. A checksum or order conflict stays an error and skips that live comparison. An embedded plan compares only the tables in that package snapshot. Another component's table stays visible to that component's own plan and is not framework drift.
- An embedded framework package with a duplicate ID or an ID outside the expected auth or jobs list fails by name. Existing migration IDs and checksums are unchanged. No data is migrated and no schema is reset.

## Unreleased — embedded framework migrations

- Auth and job migrations stay embedded in the binary. A relocated `embedded-migrate` process no longer needs the crate `migrations/` directories. `scripts/cold-start-embedded.sh` hides those directories, and CI runs that check for SQLite and for `fexu_test_relocated`.
- `inspect_framework` and the auth and jobs status commands report a missing table or a missing column from the latest applied framework snapshot as an error. The latest snapshot is the highest migration number, not the last array entry. They do not recreate the table or column and do not describe that database as fully migrated. Empty and absent application directories stay optional. Checksums of the checked-in migration files are unchanged.
- Cold-start Bash and PowerShell accept a PostgreSQL URL only when it has no query string, the decoded database name starts with `fexu_test_`, and the host is the literal form `127.0.0.1`, `localhost`, or `[::1]`. The host is not percent-decoded. Every query parameter is refused. The URL user must already be a disposable test role; the scripts do not verify that role's privileges. Both scripts require `login=ok` and a reported job. Linux CI runs the Bash script and Windows CI runs the PowerShell script.

## Unreleased — per-application browser cookies

- `AuthConfig::with_cookie_namespace` names session, anonymous, login-CSRF, reset-CSRF and reset-exchange cookies for one application. The label `fexu` keeps `fexu_session`, `fexu_anonymous`, `fexu_login_csrf`, `fexu_reset_csrf` and `fexu_reset`.
- A configured `cookie_name` still authenticates that application. Its login and reset cookies follow that name instead of the historical `fexu_*` CSRF cookies. Logout and login clear only those names. Another application's cookies are not read and are not deleted.
- The default names are unchanged, so existing `fexu_session` deployments keep their cookies. Two applications on one host must use two namespaces because browsers share cookies across ports.

## Unreleased — browser security and native admin login

- The security-header layer keeps one canonical `Referrer-Policy` only when every header field and comma-separated token is that same safe value. Any other combination is replaced by the configured policy. `nosniff` and `DENY` stay mandatory. `Host` and `X-Forwarded-*` are not origins.
- Password-reset error responses for a rejected form and a missing auth service set `Referrer-Policy: no-referrer` themselves.
- The native admin login document sends `Referrer-Policy: same-origin`. Password-reset pages keep `no-referrer`.
- `require_browser_writes` accepts `POST /admin/login` from a fresh cookie jar when `fexu_login_csrf` matches. Other writes still need a session cookie. Foreign origins and unverified `Origin: null` stay rejected.

## Unreleased — OpenAPI paths and production defaults

- The default document is `GET /api/openapi.json` and the default Swagger UI is `GET /api/docs`. `GET /openapi.json` and `GET /docs` are not mounted and are not redirected. Set `schema_path` and `path` in `[api.docs]`, or `json_path` and `ui_path` on `OpenApiOptions`, to keep the previous paths.
- `App::new` without `with_settings` follows the same omitted-section rule as `[api.docs]`. `FEXU_ENV=production` mounts no documentation routes unless the application calls `openapi`. `OpenApiOptions::default` does not read the environment. `openapi` and `without_openapi` still replace the file and the environment.
- Session-protected documentation responses, including HTML, JSON, Swagger assets, the initializer, the license files and auth failures, use `Cache-Control: private, no-store`. Public static assets keep `public, max-age=86400`.

## Historical milestone — fexu-cli 0.1.1

This block records the 0.1.1 CLI. It is not the current generator. Current `main` and the published 0.1.2 CLI write `fexu = "=0.1.2"` unless `--fexu-path` is set.

- At this milestone, `fexu new <name>` and `fexu new project <name>` wrote `fexu = "=0.1.0"` unless `--fexu-path` was set. The fullstack template keeps `features = ["admin-ui"]` on that registry dependency. The api template adds no features.
- `--fexu-path` accepts the workspace root or the `fexu` crate directory and still writes a path dependency. Cargo reads the manifest offline with `cargo metadata --no-deps`. A manifest Cargo rejects, a different package name, a missing path, or a file creates no directory.
- `fexu new <name>` is parsed by the same command as `fexu new project <name>`. Repeated or conflicting options are rejected before any files are written. `app`, `project`, and `help` remain subcommands. `fexu new help <command>` shows that command's help, and an unknown help target is rejected.
- Command arguments are read as operating-system strings. A path that is not valid UTF-8 does not panic the CLI.
- At this milestone only `fexu-cli` moved to 0.1.1. The other fifteen crates stayed at 0.1.0. That is not the current workspace: all 16 publishable crates are `0.1.2`. Generated projects pin the published `fexu` library, not the CLI version. This entry is not a crates.io publication.

## 0.1.0 — initial crates.io rollout (2026-11-14)

- First experimental `0.1.0` crates are being published in dependency order; this is a **rollout record**, not confirmation that all 16 packages exist. Verify each package in crates.io.
- SQLite now uses bundled rusqlite 0.42.0 / libsqlite3-sys 0.40.0; PostgreSQL uses sqlx-postgres/sqlx-core 0.8.6; SeaQuery builds SQL. The SQLx SQLite vendor patch and SeaORM runtime were removed (#115).
- Rust 1.89.0 is the declared minimum supported version. See [release readiness](docs/release-readiness.md) (#116).
- TestShop passed 24 SQLite tests, 24 serial PostgreSQL tests and an isolated PostgreSQL 17 Docker HTTP acceptance against `a39c952` (#118). Concurrent PostgreSQL fixtures remain tracked in #117.
- The 'Unreleased' headings below are **historical development milestones**, not separate crates.io versions. Statements in those milestones about the Cargo version, or about missing MFA, Many-to-Many, `migrate down` and OpenAPI, describe that milestone. They do not describe current `main`.

## Unreleased — Fexu, without Ferrioxid or Ferrum compatibility

- The framework, crates, CLI, configuration, environment variables, cookies, project directory and internal tables use Fexu names only. `FERRIOXID_*`, `FERRUM_*`, `ferrioxid.toml`, `ferrum.toml` and the old cookies are not read.
- Embedded auth and job migration IDs are unchanged. Table names inside those files are `_fexu_*`, and the checksums were recalculated. An existing database is not converted.
- At the time of this rename milestone, nothing was published to crates.io. The GitHub repository is [`Iam-Sanja/fexu-rs`](https://github.com/Iam-Sanja/fexu-rs). `fexu.dev` is not a live documentation site. See [the rename record](docs/fexu-rename-plan.md).

## Unreleased — Integration of pull requests #103, #102 and #104

- `ModelAdmin` narrows `AdminModelMeta`. HTML and JSON forms share validation. The audit timeline, fieldsets, JSON documents and one-to-one loads remain.
- Generated lists use keyset pages. OpenAPI 3.1, problem JSON, `/readyz` and read-only `fexu check --deploy` are on the same branch. An enabled proxy trusts only the peer allow-list.
- Embedded auth migrations are `0001` through `0006_account_security`. Embedded job migrations are `0001_jobs` and `0002_job_schedule`. TOTP, recovery codes, scheduled jobs, a process-local cache and signed storage downloads are included.
- A text value written to a JSON column is canonicalized before insert. Invalid JSON is `validation.json` and is not sent to PostgreSQL as binary jsonb.
- `FEXU_MFA_KEY` is a separate 32-byte AES-256-GCM key, encoded as 64 hex characters. New TOTP rows and recovery hashes use a `v2.` prefix. Legacy TOTP ciphertext is re-sealed after it opens. Legacy recovery hashes stay one-way HMAC values and are not rewritten. See [the threat model](docs/auth-threat-model.md).
- The Cargo package version remains `0.1.0`. Nothing was published.

## Unreleased — Integration of pull requests #97 to #100

- Embedded auth and job migrations, trusted proxy peers, `inspect_framework`, `migrate plan`, JSON documents, one-to-one loads, grouped reports and the admin audit timeline are on one branch. Project discovery reads `fexu.toml`. See [the integration record](docs/advanced-framework-integration.md).
- `FEXU_TRUST_PROXY` no longer trusts every peer. Set `FEXU_TRUSTED_PROXIES`. There is no second name for that list.
- `#[field(json)]` is a new column kind. Existing text columns are not converted. `migrate plan` is read-only.
- The Cargo package version remains `0.1.0`.

## Unreleased — API contract, checks and release notes (v0.1.0)

- Generated list routes use keyset pages (`limit`, `cursor`, `sort`, repeated `filter`) instead of a silent 100-row window with `truncated`. The read JSON omits `write_only` fields and the secret-named columns. Invalid JSON and a non-UUID id use the problem document. OpenAPI 3.1 describes the same page, parameters and read/write schemas. `info.version` is the HTTP contract `1`. The crate version stays `0.1.0`.
- `/readyz` runs `SELECT 1` and does not migrate. `fexu::serve` stops on Ctrl+C and SIGTERM. `FEXU_LOG_FORMAT=json` selects JSON logs. `fexu check --deploy` is read-only. An enabled proxy trusts only peers named by `FEXU_TRUSTED_PROXIES`. A wildcard is ignored.
- `deploy/` is a disposable Compose example. `tests/browser` opens the admin login with a fresh Playwright profile. The PostgreSQL job also runs the API contract test and a `pg_dump`/`pg_restore` roundtrip on `fexu_test_*` databases.
- Nothing was published to crates.io. See [release readiness](docs/release-readiness.md) and [the framework comparison](docs/framework-comparison.md).

## Unreleased — Fexu names only (breaking)

- Configuration discovery and generation use `fexu.toml`; metadata and runtime CSRF keys use `.fexu/`. Environment settings use `FEXU_*`, and the default session cookie is `fexu_session`. No old-name aliases are read or generated.
- Auth, jobs and all migration histories use `_fexu_*` tables. The five built-in migration definitions were renamed and resealed together; migration IDs remain unchanged. Existing database histories are incompatible and require fresh disposable databases, not automatic conversion.
- Generator, CLI help, examples, tests and current documentation use the new names. Secret exclusions and the model markers introduced in PR #24 remain intact.
- See [the earlier Ferrum cleanup](docs/ferrum-legacy-removal.md). Milestones below are historical records: names and behavior describe those earlier implementations, not current setup instructions.

## Unreleased — Admin 2.0 (v0.28)

- Die Seitenleiste gruppiert Modelle und eigene Admin-Seiten unter der App, die sie registriert hat. Modelle ohne App stehen unter dem Projektnamen. Übersicht, Benutzer, Rollen und Historie sind keine Modelle.
- `/admin/models` zeigt die erlaubten Modelle und leitet nicht mehr auf die Übersicht um. Ein Benutzer sieht nur Einträge, die er lesen darf.
- Audit-Zeitpunkte werden als UTC-Datum mit `<time>` angezeigt. Gespeicherte Unix-Sekunden bleiben unverändert. Ein Eintrag kann über Modell und Datensatz gefiltert werden, wenn die vorhandene Historie diese Zuordnung speichert.
- Formulare bestehender Datensätze und die Sprachauswahl starten sauber. Das Script sperrt Speichern und Übernehmen, bis sich ein Feld ändert, und warnt beim Verlassen. Ohne Script bleiben die Aktionen benutzbar.
- Zeilenaktionen sitzen in einem aufklappbaren Menü. Rollen werden auf der Rollenseite angelegt. Physisches Löschen von Benutzern gibt es weiterhin nicht.
- Die Cargo-Version bleibt `0.1.0`.

## Unreleased — Anwendungs-Worker (v0.27.1)

- `WorkerHost` startet den vorhandenen Worker mit den Projekt-Einstellungen, den registrierten App-Handlern und auf Wunsch dem Mail-Handler. Der Prozess startet keinen Webserver und wendet keine Migration an.
- `fexu generate worker` schreibt `src/bin/worker.rs` einmal. Eine vorhandene Datei bleibt stehen. `fexu dev` startet diesen Prozess nicht.
- `FexuApplication::register_jobs` hat eine leere Standardmethode. `App::install` ruft sie nicht auf. `examples/notes` registriert `notes_pulse` und `notes_retry` in `src/bin/worker.rs`.
- `fexu jobs inspect` zeigt Status, Handler, Version, Versuche, Zeiten und Fehlercode. Die Payload bleibt ohne `--show-payload` verborgen. Das Lease-Token erscheint nicht. Eine ausdrücklich angeforderte Payload kann weiterhin personenbezogene Daten enthalten.
- Fehlercodes bleiben auf sichere Bezeichner beschränkt. Eine Meldung mit Geheimnis-Markern wird zurückgehalten. In der Job-Zeile steht nur der Code.
- SQLite bleibt bei einer Verbindung und Parallelität 1. Die Zustellung bleibt at least once. Eine Exactly-once-Garantie gibt es nicht.
- Die Cargo-Version bleibt `0.1.0`.

## Unreleased — Hintergrundjobs (v0.27)

- `fexu-jobs` speichert Jobs in `_fexu_jobs`. Die Historie heißt `_fexu_job_migrations`. Auth-Migrationen bleiben unverändert. Der Worker migriert nicht selbst.
- Handler werden typisiert in einer `JobRegistry` registriert. Es gibt keine globale Registry. `fexu worker` startet keinen Webserver und führt nur den Mail-Handler aus. `fexu dev` startet keinen Worker.
- Claims nutzen Lease-Token. Ein abgelaufener Worker kann einen neu beanspruchten Job nicht abschließen. Wiederholungen sind auf höchstens 20 Versuche und exponentiellen Backoff begrenzt.
- Intervalle planen nach Erfolg genau eine nächste Fälligkeit in UTC. Cron gibt es nicht. Die Zustellung ist at least once.
- Passwort-Reset-Tokens bleiben außerhalb der Queue. Gewöhnliche Hinweise können als Job versendet werden. Eine SMTP-Annahme ist keine Zustellbestätigung.
- Die Cargo-Version bleibt `0.1.0`.

## Unreleased — Modellbausteine und App-Start (v0.26)

- `try_into_router` versiegelt installierte Apps und deklarierte `[app.<name>]`-Einträge vor dem Start. `into_router` bleibt ohne `Result` und startet bei einer ungültigen Registry nicht. Ohne Apps bleibt der bisherige Startweg.
- `registry.migrations` und `[app.<name>]` müssen beim Start dieselben Namen, Abhängigkeiten und Verzeichnisse nennen. Die CLI prüft nur die TOML-Seite und sagt das ausdrücklich. Diagnose bleibt lesend.
- `model_fields!` und `with_timestamps!` kopieren Felder in konkrete Models. Die Feldgruppe hat keine Tabelle. JSON und SQL bleiben flach.
- `#[field(managed = "created"|"updated")]` setzt `DateTime<Utc>` im Repository. Create- und Update-DTOs nehmen die Werte nicht an. `#[field(format = "slug"|"email")]` ergänzt die vorhandene Validierung.
- Soft Delete ist nicht umgesetzt. `fexu generate model Name --timestamps` ist optional. Die Cargo-Version und die Template-Version bleiben `0.1.0` und `0.24`.

## Unreleased — Apps und App-Registry (v0.25)

- `FexuApplication` und `App::install` registrieren Apps typisiert auf derselben `App`. Es gibt kein globales Singleton und keinen Abschnitt, der unbekannte Crates lädt. `[app.<name>]` nennt nur ein Migrationsverzeichnis und `depends_on`.
- Apps melden Modelle, `UrlSet`, Admin-Erweiterungen, Vorlagen und Staticfiles an die vorhandenen Register. Ein belegter Pfad oder eine belegte Tabelle wird abgelehnt. `merge` eines rohen Routers sieht Namen weiterhin nicht.
- `seal` prüft den Migrationsgraphen und die Admin-Registry und wendet keine Migration an. `into_router` bleibt ohne `Result`.
- App-Migrationen schreiben `shop:0001_initial` in `_fexu_migrations`. Die Datei-ID und die Prüfsumme bleiben unqualifiziert. Alte Zeilen ohne `:` bleiben gültig und werden nicht neu zugeordnet.
- Tera erhält `url(name=..., ...)`. Das Ergebnis wird von Tera kodiert. Eine fehlende Route nennt nur den angeforderten Namen. `views::require_mutation` prüft POST über `AuthService::authenticate_csrf`.
- `fexu generate app` legt `src/apps/<name>/` an und überschreibt nichts. Die Template-Version bleibt `0.24`. `examples/notes` ist eine externe App-Crate. myshop und seine Migrationen bleiben unverändert.
- Die Cargo-Version bleibt `0.1.0`.

## Unreleased — Settings, URLs und Views (v0.24)

- `Settings` liest `fexu.toml`, prüft Defaults, Datei und Umgebung und bleibt ohne globales Singleton. `[custom.<name>]` wird über `custom_settings` in eine `Deserialize`-Struktur gelesen. Unbekannte andere Schlüssel bleiben Fehler.
- `FEXU_ENV=production` zusammen mit aktivem Debug ist ein Fehler. `FEXU_DEBUG` akzeptiert nur `true` und `false`. `BIND_ADDRESS` darf nicht mit `0.0.0.0` beginnen. `Debug` von `ProjectConfig` schwärzt Zugangsdaten in der Datenbank-URL.
- `UrlSet` registriert Axum-Routen unter `bereich.name`. `App::urls` hängt sie an denselben `AppState`. `/admin`, `/auth` und die bekannten Auth-Pfade bleiben reserviert. `RouteMap::path` löst Namen auf und lehnt unsichere Parameter ab.
- `fexu::views` rendert Tera, JSON und lokale Redirects und bildet 400, 401, 403, 404, 409, 422 und 500 auf HTML oder das bestehende `problem_json` ab. `require_user`, `require_staff`, `require_permission` und `require_object_read` nutzen den vorhandenen Auth-Dienst.
- Neue Projekte erhalten `src/settings.rs` und `src/urls.rs`. Fullstack zusätzlich `src/views/home.rs` auf `/home`. Die Template-Version ist `0.24`. `fexu upgrade` ersetzt keine Projektdatei. Eine ältere Version wird `project.template.outdated`.
- Bestehende `main.rs` mit `App::new`, `register` und `merge` bleiben gültig. `AppState` hat keine neuen Felder. Die Cargo-Version bleibt `0.1.0`. API-Vorlagen behalten die HTML-Startseiten, weil `templates.enabled` wahr bleibt.

## Unreleased — E-Mail und Passwort-Reset (v0.23)

- `fexu-mail` stellt `disabled`, `console`, `memory` und `smtp` bereit. SMTP nutzt STARTTLS oder implizites TLS, prüft Zertifikate und liest das Passwort nur aus `FEXU_SMTP_PASSWORD`. Ein Request versucht den Versand einmal.
- `0004_password_reset.json` speichert Reset-Hashes, Austausch-Hashes und eine Outbox ohne Roh-Token. `0001` bis `0003` bleiben unverändert.
- `/auth/password-reset` antwortet für bekannte, unbekannte und deaktivierte Adressen gleich. Der Abschluss hasht vor der Transaktion, verbraucht den Token bedingt, ändert das Passwort, widerruft die Sitzungen und schreibt das Audit gemeinsam.
- Hinweise sind `Notice` mit deutschen und englischen Text- und HTML-Vorlagen. `AccountDeactivated` ist aufrufbar und nicht an die Benutzerpflege gehängt.
- Neue Projekte setzen `[mail] backend = "disabled"`. `fexu check` verbindet sich nicht mit SMTP. `fexu upgrade` überschreibt keine `fexu.toml`. Die Template-Version dieses Stands war `0.21` und ist seit v0.24 `0.24`.
- Die Cargo-Version bleibt `0.1.0`. Eine angenommene SMTP-Antwort ist keine Zustellgarantie. Der Workspace-Lauf mit Formatprüfung, Clippy, Tests und Build ist grün. Die ignorierten PostgreSQL-Laufzeittests wurden nicht ausgeführt. Der rustc-Absturz aus v0.21.1 bleibt ungeklärt.

## Unreleased — Erweiterbarer Admin (v0.22)

- `AdminRegistry` registriert eigene Seiten unter `/admin/pages/{key}`, eigene Sammelaktionen, Listenfilter, Formular-Widgets und Tera-Vorlagen. `seal` prüft die Kombination vor dem Start.
- Eine Seite verlangt Staff und einen Code `resource.action`. POST ohne CSRF bleibt 403. Reservierte Namen und Vorlagen mit Pfad oder `|safe` werden abgelehnt.
- Eine eigene Aktion schreibt nur deklarierte Spalten. Der Handler plant die Änderung. Fexu führt sie in der bestehenden Sammeltransaktion über `update_in` aus und schreibt das Audit.
- Filter und Widgets ändern keine Rechte. Versteckte Felder bleiben versteckt. Fremdschlüssel behalten das eingebaute Auswahlfeld.
- myshop zeigt die Bestellübersicht, die Aktion `mark_processed`, den Statusfilter, ein Textfeld für den Kunden und `templates/admin/orders_report.html`.
- Die Cargo-Version bleibt `0.1.0`. Bestehende `AdminAction`-Literale für `Delete` und `SetBool` bleiben gültig. Ein externes `match` auf `ActionOperation` braucht den Zweig `Custom`.

## Unreleased — Windows-Teststabilität (v0.21.1)

- Der Generator-Test begrenzt verschachtelte Cargo-Builds auf höchstens zwei Jobs. Das gilt nur für die Kindprozesse dieses Tests und ändert die globale Umgebung nicht.
- rustc 1.98.1 ist bei unbegrenzten Release-Builds dieses Tests mit `0xc0000005` und `0xc0000409` abgestürzt. Die Ursache ist nicht aufgeklärt. Danach waren ein Workspace-Lauf mit `CARGO_BUILD_JOBS=2` und `--test-threads=2` sowie ein uneingeschränkter `cargo test --workspace --offline` erfolgreich. Der uneingeschränkte Lauf nutzt dieselbe Kindprozess-Grenze von höchstens zwei Jobs. Das erklärt den Compilerabsturz nicht.
- Diagnoseprüfungen für eine unlesbare SQLite-Datei, eine unbekannte Migration und ein nicht geladenes Schema behaupten keinen Erfolg. Die Cargo-Version bleibt `0.1.0`.

## Unreleased — Projekt-Upgrade und Migrationsdiagnose (v0.21)

- Ein gemeinsamer Inspector liest Auth-Historie `_fexu_auth_migrations` und App-Historie `_fexu_migrations`. `check`, `doctor`, `migrate status`, `dev` und `upgrade --check` sowie `--dry-run` legen keine Tabelle und keine SQLite-Datei an.
- `fexu migrate status` trennt Auth und App, nennt ausstehende Migrationen und bleibt dabei erfolgreich. Checksum-, Reihenfolge- und unbekannte IDs beenden ihn mit Exitcode 1.
- `fexu check --strict` beendet Warnungen mit Exitcode 2. Ohne `--strict` bleiben Warnungen bei Exitcode 0. Fehler bleiben Exitcode 1.
- `fexu dev` warnt vor dem Start und migriert nicht.
- `fexu upgrade --yes` legt nur ein fehlendes Legacy-Manifest `.fexu/project.json` an. Unbekannte, geänderte und fehlende Dateien werden nicht ersetzt. Neue Projekte erhalten ein Manifest mit SHA-256 und Template-Version `0.21`.
- `admin-ui` bleibt gültig. Die Cargo-Version bleibt `0.1.0`.
- Die ignorierten PostgreSQL-Laufzeittests wurden nicht ausgeführt.

## Unreleased — Transaktionen (v0.20)

- `fexu_db::conclude` committet nur bei Erfolg. Auth-Methoden `*_on` und `ManagedModel::*_in` schreiben auf einer übergebenen Transaktion und öffnen keine zweite.
- Verzeichnisänderungen in HTML und JSON schreiben Auth-Zustand, Sitzungswiderruf und Audit in einer Transaktion. Der Argon2id-Hash entsteht vor der Schreibsperre. Passwörter, Hashes und Tokens stehen nicht im Audit. CLI-Auth bleibt ohne dieses Audit.
- `0003_audit_operation.json` ergänzt `operation_id`. `0001` und `0002` bleiben unverändert. Ältere Audit-Zeilen bleiben lesbar.
- `admin_inline` akzeptiert `|form` und weitere Optionen. Ein solches Formular speichert Elternobjekt und eine Has-Many-Ebene gemeinsam. `save=rows` ändert nur den Entwurf. Ein veralteter Fingerabdruck antwortet mit `409`.
- myshop erhält `orders` und `order_lines` in `0005_orders.json`. `0001` bis `0004` bleiben unverändert.
- Die Cargo-Version bleibt `0.1.0`. Der Workspace-Lauf mit Formatprüfung, Clippy, Tests und Build ist grün. Die ignorierten PostgreSQL-Laufzeittests wurden nicht ausgeführt.

## Unreleased — Datum und Uhrzeit (v0.19)

- `ColumnKind` kennt `Date`, `Time` und `DateTime`. Die Rust-Typen sind `chrono::NaiveDate`, `chrono::NaiveTime` und `chrono::DateTime<Utc>`.
- SQLite speichert kanonischen Text: `YYYY-MM-DD`, `HH:MM:SS` und RFC 3339 mit `Z`. PostgreSQL nutzt `DATE`, `TIME` und `TIMESTAMPTZ`. Die PostgreSQL-Laufzeittests bleiben ungetestet, wenn kein Server erreichbar ist.
- Eine Textspalte wird nicht stillschweigend zu einem Datum. `plan_change` blockiert diese Änderung.
- `0004_events.json` hängt die Tabelle `events` an. `0001` bis `0003` und `0002_admin_journal` bleiben unverändert.
- JSON verwendet dieselben kanonischen Zeichenketten. Andere Offsets als UTC sind `validation.datetime_offset`.
- HTML nutzt `date`, `time` und `datetime-local`. Das lokale Feld ist als UTC beschriftet und wird nicht in die Rechnerzeitzone umgerechnet.
- `admin_date_hierarchy` filtert Listen nach UTC-Jahr, Monat und Tag. Die Zählung respektiert Suche, Filter und Query-Scope und bleibt bei 100 Gruppen.
- Die Cargo-Version bleibt `0.1.0`.
- v0.19 ist abgeschlossen. Der Workspace-Lauf mit Formatprüfung, Clippy, Tests und Build ist grün. Die ignorierten PostgreSQL-Laufzeittests wurden nicht ausgeführt.

## Unreleased — Django-Admin-Parität II (v0.18)

- Formularwerte überleben die Fremdschlüssel-Auswahl in einem sitzungsgebundenen Entwurf. Die URL trägt nur die zufällige Draft-ID und den gewählten Schlüssel. Passwörter, Hashes, CSRF und unbekannte Felder werden nicht gespeichert. Lebensdauer 30 Minuten, höchstens 8 KiB, höchstens 20 Entwürfe je Sitzung.
- `admin_inline = "name=tabelle.spalte"` zeigt eine Has-Many-Liste am Elterndatensatz. Ein neuer Kinddatensatz entsteht in einem eigenen Formular. Der Parent-Fremdschlüssel kommt aus der URL und überschreibt den POST. Die Create-Policy bleibt.
- Listen können registrierte Sammelaktionen ausführen: Löschen, und bei einem sichtbaren Bool-Feld `active` Aktivieren und Deaktivieren. Die erste POST-Anfrage schreibt nur einen Entwurf. Die Bestätigung verlangt `confirm=1` und CSRF. Eine verweigerte Zeile oder ein Fremdschlüsselfehler rollt die ganze Auswahl zurück.
- Eigene Aktionen registriert `AdminRegistry::action` als `AdminAction` mit `ActionOperation::Delete` oder `SetBool`. Der HTTP-Name führt keinen Code und kein SQL aus.
- `_fexu_admin_audit` zeichnet erfolgreiche Modelländerungen in derselben Transaktion auf. Verzeichnisereignisse folgen dem Auth-Schreibvorgang und sind nicht dieselbe Transaktion. Superuser sehen die Historie. Anderes Staff sieht nur eigene Ereignisse. Passwörter, Hashes, Tokens und als sensibel markierte Felder fehlen in der Zusammenfassung.
- Die Cargo-Version bleibt `0.1.0`. Datum und Uhrzeit folgen in v0.19.

## Unreleased — Django-Admin-Parität I (v0.17)

- Listen nutzen `list_display`, `list_link`, `admin_ordering`, `admin_per_page`, `filterable` und `searchable` aus den bestehenden Metadaten. Die HTML-Seite liegt zwischen 1 und 100. Es gibt kein unbegrenztes „alle zeigen“. Ein unbekanntes `sort` bleibt 422.
- `admin_fieldset` und `#[admin(fieldset)]` teilen Formulare in benannte Abschnitte. Optionale Abschnitte sind `details`. Ohne Deklaration bleibt eine unbenannte Gruppe.
- Modellformulare senden `save=detail`, `save=edit` oder `save=new`. Nur ein erfolgreiches Schreiben antwortet mit 303 auf eine serverseitig gebaute Admin-URL. Ein anderer Wert schreibt nicht.
- Nach einem Validierungsfehler bleiben E-Mail, Text, Auswahl und Häkchen. Passwortfelder haben keinen `value`. CSRF-Tokens werden nicht protokolliert.
- Fremdschlüssel über 100 Zeilen haben eine GET-Auswahlseite mit Suche, Seitengröße und Query-Scope. Eine UUID, die der Benutzer am registrierten Ziel nicht lesen darf, wird abgelehnt.
- Datum und Uhrzeit sind nicht ergänzt. `ColumnKind` bleibt `Uuid`, `Text`, `BigInt` und `Boolean`.
- Die Cargo-Version bleibt `0.1.0`.

## Unreleased — Benutzerverwaltung und Relationen (v0.16)

- Staff-Superuser legen Benutzer im Admin an und ändern E-Mail, Aktiv, Staff und Rollen. Das Passwort wird mit derselben Argon2id-Prüfung wie in der CLI gesetzt. Superuser bleibt der CLI vorbehalten. Es gibt kein physisches Löschen.
- Deaktivieren, Staff ändern, Rollen, Rechte, Anlegen, Profil und Passwort verlangen serverseitig `confirm=1`. Fehlende oder andere Werte ändern nichts. Die Prüfung ersetzt weder CSRF noch die Staff-Superuser-Prüfung. Geschützte Superuser und die eigene Sperre bleiben 403.
- Passwortänderung und Deaktivierung widerrufen die Sitzungen des Ziels. Staff-Entzug gilt bei der nächsten Anfrage, weil die Sitzung den Benutzer neu lädt.
- Fremdschlüssel in Liste und Detail zeigen ein konfiguriertes Textfeld. Die UUID bleibt als technische Referenz. Auflösung ist eine begrenzte Abfrage je Zieltabelle und Query-Scope. Filter für Bool, Fremdschlüssel und Zahl sind Auswahl- oder Zahlenfelder.
- Fehlerseiten lesen das Superuser-Flag aus der Sitzung. Generator-Kindprozesse bekommen eine eigene SQLite-Datei und übernehmen keine geerbte `DATABASE_URL`.
- Die Cargo-Version bleibt `0.1.0`.

## Unreleased — Admin-Gestaltung (v0.15)

- Die Admin-Fläche nutzt Abstands-, Typo- und Farbtokens. Formulare sind Feldgruppen mit einheitlicher Kontrollhöhe, höchstens 40rem breit. Tabellen trennen lesbare Felder von gekürzten UUIDs, Suche und Filter von der Hauptaktion.
- Die aktuelle Navigation ist unterstrichen und per `aria-current` benannt. Unter 800 Pixel bleibt sie eine offene Linkliste.
- Rollen werden aus vorhandenen Namen gewählt. Eine unbekannte Rolle legt der Zuweisungs-POST nicht an. Sicherheitskritische Verzeichnisaktionen verlangen im Browser eine Bestätigung. Die Prüfung von Sitzung, Staff-Superuser und CSRF ist unverändert.
- Helle Projektfarben, auf denen Weiß unter 4,5:1 liegt, färben die Tür nicht. Im Dunkeln bleibt die Tür bei der Nachtfläche. Gefahrentext im Dunkeln ist dunkel auf der hellen Gefahrenfläche.
- Ein boolesches Feld ohne gesendeten Wert übernimmt den Spaltenstandard. `default = true` ist im Neuanlageformular angehakt. Ein gespeicherter Wert hat Vorrang.
- Die Cargo-Version bleibt `0.1.0`.

## Unreleased — Admin P0 (v0.14)

- Angemeldete Benutzer ohne Staff erhalten eine HTML-403-Seite mit Abmeldung per POST. Die Abmeldung prüft weiter Sitzung und CSRF und verlangt kein `is_staff`. Ein fehlendes oder fremdes Token widerruft die Sitzung nicht.
- `is_staff`, `is_superuser` und `is_active` bleiben getrennte Flags. Die CLI erklärt die gesetzten Flags. `--superuser` ohne `--staff` setzt Staff nicht.
- Listen ohne weiteres `list_display` zeigen das erste sichtbare Textfeld, sonst ein anderes sichtbares Feld, und danach die ID. Explizite `list_display`-Felder haben Vorrang. Verborgene und sensible Felder bleiben unsichtbar.
- Werkzeugleiste, Formularabstand und der Rollenabschnitt haben mehr Abstand. Die Rollenauswahl bleibt ein Textfeld.
- Die Cargo-Version bleibt `0.1.0`.

## Unreleased — Admin-Login und lokale Origins (v0.13.1)

- `POST /admin/login` scheitert nicht mehr, nur weil die erlaubten Origins fest auf Port 3000 stehen. Die Loopback-Origins kommen aus der Bind-Adresse des Prozesses (`fexu.toml` oder `BIND_ADDRESS`).
- `FEXU_ALLOWED_ORIGINS` bleibt die explizite Liste und wird nicht erweitert. Der Host-Header der Anfrage fließt nicht in die Liste ein. `Origin: null` bleibt abgelehnt, außer `Sec-Fetch-Site` ist genau `same-origin`.
- Eine abgelehnte HTML-Anmeldung protokolliert nur einen Grundcode (`origin_rejected`, `form_token_missing`, `login_csrf_missing`, `login_csrf_mismatch`), nie Cookie oder Token.
- Die Cargo-Version bleibt `0.1.0`.

## Unreleased — Nativer Admin (v0.13)

- Die Oberfläche unter `/admin` ist serverseitiges HTML. Axum, Tera, CSS und ein optionales Script ersetzen React, Vite und Node.js. Die JSON-API unter `/admin/api` bleibt.
- Login nutzt das kurzlebige Cookie `fexu_login_csrf`, solange noch keine Sitzung existiert. Schreibende Formulare verwenden das bestehende Sitzungs-HMAC im Feld `csrf_token`. `next` bleibt auf interne `/admin`-Pfade beschränkt.
- Listen, Formulare, Details, Löschen und das Benutzerverzeichnis laufen über GET und POST. Erfolg antwortet mit 303. Deutsch und Englisch kommen aus einem festen Katalog. Theme und Sprache liegen in HttpOnly-Cookies.
- `apps/admin-ui` ist entfernt. Das Feature `admin-ui` bleibt leer, damit bestehende Projektdateien weiter kompilieren. Die Cargo-Version bleibt `0.1.0`.

## Unreleased — Formulare, Staticfiles, Uploads und Middleware (v0.12)

- Typisierte Formulare prüfen Pflicht, Länge, Zahl, Bool, UUID, E-Mail, URL und Kreuzfelder. HTML wird escaped. Unbekannte Felder werden abgelehnt. Ein Derive-Makro gibt es nicht.
- HTML-Formulare verwenden das bestehende HMAC-CSRF, sobald eine Sitzung vorhanden ist. Öffentliche Formulare ohne Cookie bleiben ohne zweiten Mechanismus. Das Kontaktbeispiel versendet keine E-Mail.
- Statische Dateien kommen nur aus dem konfigurierten Root, mit MIME, Länge, Cache und ETag. Admin-Assets bleiben unter `/admin`.
- Lokaler Speicher nutzt UUID-Dateinamen, Inhaltserkennung, Größenlimit und Owner-Isolation. Uploads sind nicht montiert, bis `routes` eingehängt wird. S3 und Virenscanner sind nicht enthalten. Metadaten liegen neben der Datei, ohne neue Migration.
- Request-ID, Access-Log, Sicherheitsheader und Body-Limit laufen über Axum und Tower. Eingehende Request-IDs werden ignoriert. Query, Cookies und Tokens werden nicht protokolliert.
- Neue Projekte erhalten `static/`, `media/` und die Abschnitte `[static]` und `[storage]`. Die Cargo-Version bleibt `0.1.0`.

## Unreleased — Internationalisierung, Settings-Anbindung und Admin (v0.11)

- Der Admin übersetzt sichtbare Texte über Kataloge unter `apps/admin-ui/src/i18n/locales/{de,en}`. Ein Wechsel speichert `fexu-locale` und setzt `lang` am Dokument, ohne die Seite neu zu laden.
- API-, Auth- und Admin-Fehler enthalten `code`, optional `field` und leere `params`. `detail` und die HTTP-Statuscodes bleiben. Falsche E-Mail und falsches Passwort teilen sich weiter `auth.invalid_credentials` und denselben Text. SQL und `password_hash` werden nicht ausgegeben.
- `GET /admin/api/config` ist öffentlich und enthält nur Titel, Kopfzeile, Anwendungsname, geprüfte Farbe, Sprachen und Währung. Die Farbe muss `#rgb` oder `#rrggbb` sein.
- Startseiten wählen die Sprache über `?lang=`, danach `Accept-Language`, dann `default_locale`, dann `fallback_locale`. Der Wert wird nicht als Dateipfad verwendet.
- `branding.currency` ist ein ISO-4217-Code. Die Oberfläche formatiert Zahlen, Datum und Währung mit `Intl`. Cent-Beträge an Feldern auf `_cents` bleiben ganze Zahlen.
- Das Benutzerverzeichnis zeigt Rollen, sortiert und blättert lokal und bestätigt Deaktivieren, Staff-Entzug, Rechteentzug und das Aufheben einer Rollenzuordnung.
- Die CLI übersetzt die zentralen Erfolgsmeldungen von `new`, `generate model` und `dev` über `FEXU_LOCALE` oder `default_locale`. Befehlsnamen und die Ausgaben von `migrate` bleiben stabil.
- Die Cargo-Version bleibt `0.1.0`. Nicht enthalten bleiben OAuth, MFA, GraphQL, WebSockets, Mandanten, Plugins, Cloud-Deployments und `migrate down`.

## Unreleased — Settings, Vorlagen und Admin-Oberfläche (v0.10)

- `fexu.toml` kennt Projekt, Server, Auth, Vorlagen und Branding. Unbekannte Schlüssel bleiben Fehler. `DATABASE_URL`, `FEXU_SESSION_HOURS` und `FEXU_IDLE_MINUTES` überschreiben die Datei.
- Neue Projekte rendern `/` mit Tera. Dazu gehören Layout, Startseite, 404 und 500. API-Projekte verlinken den Admin nicht.
- Die Admin-Oberfläche hat gemeinsame Buttons, Felder, Suche, Filter, Trefferzahl und ein durchsuchbares Benutzer- und Rollenverzeichnis. Deutsch und Englisch sind als Katalog vorbereitet. Die Cargo-Version bleibt `0.1.0`.

## Unreleased — Entwicklerwerkzeuge und Create-Policies (v0.9)

- `ObjectPolicy::can_create` prüft Create-Eingaben vor dem INSERT. Der Standard ist Ablehnung. Superuser folgen der bisherigen Semantik und überspringen die Objektregel. REST und Admin verwenden dieselbe Regel. Die Antwort ist 403, `create policy rejected the record`. Fehlende Pflichtfelder bleiben 422.
- Das Cargo-Feature `admin-ui` bettet Admin-Assets ein. Ohne das Feature kompiliert eine API auch ohne Frontend-Build. Mit dem Feature fehlt `apps/admin-ui/dist/index.html` als Build-Fehler. `FEXU_ADMIN_DIST` bleibt der Entwicklungs-Override.
- `fexu new`, `dev`, `check`, `doctor`, `generate model` und `build` sind implementiert. Vorlagen sind `api` und `fullstack`. Solange Fexu nicht veröffentlicht ist, verbindet `--fexu-path` das neue Projekt mit diesem Repository.
- Die Cargo-Version bleibt `0.1.0`. v0.9 ist der Funktionsstand, keine Paketversion. Automatisches Setzen der Besitzer-ID aus der Sitzung ist geplant und nicht implementiert.
- Nicht enthalten: OAuth, MFA, GraphQL, WebSockets, Plugins, Mandanten, automatische Cloud-Deployments und `migrate down`.

## Unreleased — Stabilität, Sicherheit und Auslieferung (v0.8.1)

- `GET /auth/csrf` berechnet ein HMAC-Token aus Sitzungs-ID, Session-Hash und stabilem Schlüssel. Ein zweiter Tab ersetzt das Token nicht.
- Objektregeln liefern `QueryScope`. REST und Admin filtern Listen, Zähler, Details, PATCH und DELETE mit derselben SQL-Bedingung. Ohne ausdrücklichen Scope bleibt `None`.
- Das Admin-Frontend wird beim Rust-Build aus `apps/admin-ui/dist` eingebettet. `FEXU_ADMIN_DIST` bleibt ein Entwicklungs-Override. Node.js läuft zur Laufzeit nicht.
- Admin-Listen enthalten `total`. Ungebundene Objektregeln bleiben 403. Fehlerantworten nutzen weiterhin Problem-Details und geben keine Datenbanktexte, Hashes oder Tokens aus.
- Nicht enthalten: OAuth, MFA, GraphQL, WebSockets, Plugins, Mandanten, JWT und ein neues Migrationsformat. `0001`, `0002` und `0003` bleiben unverändert. Die Cargo-Version bleibt `0.1.0`.

## Unreleased — Automatischer Admin

- Neue Crate `fexu-admin` und React-Anwendung `apps/admin-ui`. Modelle mit `admin = true` erscheinen nach expliziter `AdminRegistry`-Registrierung.
- Admin-Metadaten hängen am `FexuModel`-Trait und ändern `ColumnSpec` nicht. Bestehende Migrationen bleiben gültig.
- HTTP unter `/admin/api`. Die Oberfläche wird aus `apps/admin-ui/dist` oder `FEXU_ADMIN_DIST` ausgeliefert. Ohne Build antwortet `/admin` mit 503.
- `GET /auth/csrf` rotiert das sitzungsgebundene CSRF-Token, ohne die Sitzung zu ersetzen.
- Benutzer- und Rollenverzeichnis nur für Staff-Superuser. Superuser-Vergabe ist blockiert. Passwort-Hashes verlassen den Server nicht.
- Objektregeln blockieren Admin-Listen und Fremdschlüssel-Auswahlen, bis ein SQL-Scope existiert.
- myshop registriert Produkt, Kategorie und interne Notiz im Admin. `0001`, `0002` und `0003` sind unverändert.
- Nicht enthalten: OAuth, MFA, Plugin-System, Drag-and-Drop-Dashboard, GraphQL, WebSockets, Mandanten.

## Unreleased — Authentifizierung, Sitzungen und Berechtigungen

- Neue Crate `fexu-auth` mit Argon2id, serverseitigen Sitzungen, HttpOnly-Cookie `fexu_session`, CSRF-Token und prozesslokalem Login-Limit.
- Tabellen `_fexu_users`, `_fexu_sessions`, `_fexu_roles`, `_fexu_permissions`, `_fexu_user_roles` und `_fexu_role_permissions`. Historie `_fexu_auth_migrations`, Datei `crates/fexu-auth/migrations/0001_auth_schema.json`.
- HTTP: `POST /auth/login`, `POST /auth/logout`, `GET /auth/me`, `POST /auth/change-password`.
- Modelle: `permissions` und `object_policy`. Standard bleibt Verweigerung. `allow_anonymous = true` bleibt die öffentliche Demo-Freigabe.
- Objektregeln ohne SQL-Scope blockieren Listen. Ein abgelehnter Einzeldatensatz antwortet mit 404.
- CLI: `admin create-user`, `auth list-users` und Befehle für Rollen. `migrate up` wendet Auth-Migrationen zuerst an. Kein voreingestelltes Admin-Passwort.
- myshop: geschützte `InternalNote` und `0003_internal_notes.json`. Produkte und Kategorien bleiben anonyme Demo-Routen.
- `0001_initial.json` ist unverändert. Die Cargo-Version bleibt `0.1.0`.
- Nicht enthalten: OAuth, MFA, JWT für externe APIs, E-Mail-Reset. Der Admin folgt in v0.8.

## Unreleased — Constraints, Foreign Keys und typisierte Beziehungen

- `#[field(unique)]` und `#[fexu(unique_together = "a,b")]` erzeugen einen benannten Unique Index. Mehrere `NULL`-Werte bleiben erlaubt.
- `#[field(index)]` und `#[fexu(index_together = "a,b")]` erzeugen sekundäre Indizes. Ein Primärschlüssel oder Unique Constraint wird nicht doppelt indiziert.
- `#[field(foreign_key = "tabelle.spalte", on_delete = "restrict|cascade|set_null")]` erzeugt einen echten Foreign Key. `ON UPDATE` bleibt `NO ACTION`. `set_null` verlangt eine nullable Spalte.
- Belongs-To und Has-Many laden typisierte Modelle. Die Gegenrichtung wird explizit deklariert. Eager Loading fehlt.
- Snapshots der Formatversion 1 nehmen die neuen Objekte auf, lassen leere Listen weg und lesen alte Dateien weiter. `0001_initial.json` behält die Checksum `06393cd03c3d2afb2e4fbe111d0cf8430caf2ef0eaeda3c503d21edaf3f7a026`.
- Neue Operationen: `add_unique_constraint`, `drop_unique_constraint`, `add_index`, `drop_index`. `add_foreign_key` und `drop_foreign_key` werden erkannt und blockiert. Ein Foreign Key auf einer neuen Spalte hängt an `add_column`.
- Unique- und Foreign-Key-Verletzungen werden HTTP 422. SQLite-`RESTRICT` nutzt den erweiterten Code 1811 mit der festen Meldung `FOREIGN KEY constraint failed`.
- myshop erhält `Category`, ein optionales `Product.category_id` und `0002_categories_and_product_relations.json`.
- Die Cargo-Version bleibt `0.1.0`.

## Unreleased — Explizite Umbenennung, SQLite-Umbau und Baseline

- `RenameColumn` und `RenameTable` bleiben Daten erhalten und werden nicht aus einem Drop plus Add erraten.
- SQLite baut unterstützte Spaltenänderungen als transaktionale Kopie um. Geprüft werden `string` ↔ `i64`, Nullbarkeit und Bool-Defaults. `NULL` bei einer `NOT NULL`-Verschärfung blockiert ohne Ersatzwert.
- PostgreSQL führt dieselben unterstützten Änderungen per `ALTER COLUMN` aus. Der SQLite-Umbau läuft dort nicht.
- `fexu migrate baseline` schreibt nach `--confirm` nur Historieneinträge, wenn das SQLite-Schema zum letzten Migrationsziel passt. Destruktive oder typändernde Ketten werden nicht markiert. PostgreSQL-Baseline bricht ab.
- `fexu migrate reseal` erneuert die Checksum einer noch nicht angewendeten Datei.

## Unreleased — Versionierte Migrationen

- Neue Crate `fexu-migrations` mit Snapshot, Diff, Checksum, Historie und Runner für SQLite und PostgreSQL.
- CLI: `fexu migrate make`, `fexu migrate up`, `fexu migrate status`. Modelle kommen über `fexu.toml` und `myshop --print-schema`, nicht über Quelltextanalyse.
- Sichere Operationen: neue Tabelle, nullable Spalte, boolesche NOT-NULL-Spalte mit Default. Löschungen nur mit `--allow-destructive`.
- Primärschlüsseländerungen und nicht geprüfte Typänderungen werden abgelehnt. Umbenennung und der begrenzte Umbau stehen im neueren Eintrag.
- `myshop --bootstrap` legt nichts mehr an und markiert vorhandene Tabellen nicht als migriert.
- Breaking Change: der bisherige Bootstrap-Start erzeugt kein Schema mehr. Neue Datenbanken brauchen `fexu migrate up`.

## Unreleased — SQLite als lokale Standarddatenbank

- Ohne `DATABASE_URL` verwendet myshop `sqlite://db.sqlite3?mode=rwc` im Arbeitsverzeichnis.
- PostgreSQL bleibt über `DATABASE_URL` unterstützt. Docker ist optional.
- DDL und CRUD laufen über eine SeaQuery-Schicht in `crates/fexu-db/src/sql.rs`. Handler bleiben dialektunabhängig.
- SQLite speichert UUID als Text und Bool als Integer `0`/`1`. Die JSON-API bleibt für beide Backends gleich.
- SQLite-Verbindungen nutzen eine Pool-Verbindung und `PRAGMA foreign_keys=ON`. `sqlite::memory:` bleibt dadurch eine Datenbank.
- `sqlite_http_roundtrip` läuft in `cargo test --workspace` und fasst die lokale Datei nicht an. `postgres_http_roundtrip` bleibt ignoriert.
- Breaking Change: `FexuModel::schema_sql` erwartet `DatabaseKind` und liefert `String`. Das bisherige myshop-Default war eine PostgreSQL-URL.

## Unreleased — CRUD mit PATCH und DELETE

- Jedes registrierte Modell erhält `PATCH /{id}` und `DELETE /{id}` zusätzlich zu Liste, Einzelabruf und POST.
- Das Makro erzeugt `{Model}Update`. Jedes änderbare Feld ist ein `PatchField<T>` mit den Zuständen `Missing`, `Null` und `Value`.
- Fehlende PATCH-Schlüssel behalten den gespeicherten Wert. `{}` liefert den Datensatz unverändert mit HTTP 200.
- JSON-`null` auf einer `NOT NULL`-Spalte ergibt HTTP 422. JSON-`null` auf `Option<T>` schreibt SQL `NULL`.
- `#[field(readonly)]` und der Primärschlüssel sind nicht im Update-DTO. Unbekannte Felder lehnt Serde ab.
- `DELETE` ist an `WHERE "id" = $1` gebunden. HTTP 204 hat keinen Körper. Eine zweite Löschung derselben UUID ergibt HTTP 404.
- Nullable Spalten sind `Option<String>`, `Option<i64>`, `Option<bool>` oder `Option<Uuid>`. `id` bleibt Pflicht und nicht null.
- Breaking Change: `ModelRepository` verlangt jetzt die zugehörigen Typen `Update` sowie die Methoden `update` und `delete`.
- Der PostgreSQL-HTTP-Test deckt PATCH, DELETE, 403 und Nullable-Felder ab, bleibt `#[ignore]` und wurde hier nicht gegen eine Datenbank ausgeführt.

## Unreleased — API detail endpoint and documentation

- Added generated, typed `ModelRepository::get(UUID)` and `GET /{id}` routes.
- Missing records return HTTP 404 with the shared Fexu error body.
- Detail routes remain denied (403) for models without `allow_anonymous = true`.
- Tightened the PostgreSQL integration-test precondition; no silent success without `DATABASE_URL`.
- Documented the actual required Serde derives on model structs.

## 0.1.0 — source prototype

- Cargo workspace, FexuModel macro, SeaORM PostgreSQL repository, Axum GET/POST routes.
- Typed create DTOs and typed model reads; 100-row list cap with `truncated` indicator.
- Required and trimmed string-length validation and Boolean SQL `DEFAULT TRUE/FALSE`.
- Shared error response for Fexu validation and permission errors.
- Optional PostgreSQL HTTP integration test, demo app, Docker Compose, and modular documentation.
- Compilation and runtime verification of subsequent changes remain outstanding in this environment.
