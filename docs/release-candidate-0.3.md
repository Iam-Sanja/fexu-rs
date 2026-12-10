# Fexu 0.3.0 — development and release acceptance

**Planning baseline:** `8ac4b50` (2026-11-24). Published version: 0.2.0. Development version: 0.3.0-dev.1. This is a plan, not a release approval or test report.

## Development gates

- [ ] Validate the coordinated 16-crate version and 23 workspace package lock entries with Cargo; leave third-party resolutions unchanged. Keep the default registry generator pinned to published 0.2.0.
- [ ] Run `cargo fmt --all -- --check`, `cargo check --workspace --all-targets --locked`, `cargo clippy --workspace --all-targets --locked -- -D warnings`, `cargo test --workspace --locked`, `cargo +1.89.0 check --workspace --all-targets --locked`, and `cargo audit`.
- [ ] Pass Windows/Linux, PostgreSQL ignored tests, browser tests and documentation gates; review actual results, not only source presence.

## New published 0.2.0 upgrade acceptance (#92, #93)

The first CI slice extends the existing fullstack fixture to the actual registry release 0.2.0 on both backends, with a documented one-line repair of the historical generator before baseline compilation. It also checks fresh API/fullstack registry scaffolding with the development CLI. Both new fullstack upgrade jobs passed on PR #262 (CI run 45380382399); the PR merged as `1703161`. Existing 0.1.2 regressions passed, including identity and privilege checks with the original session cookie. Media and broader API upgrade acceptance remain separate tasks.

- [ ] Install the exact published 0.2.0 CLI in a disposable clean-room directory; generate API and fullstack projects with registry dependencies. Do not substitute a source-only fixture for the published baseline.
- [ ] Seed real rows, relationships, migration history, users, roles, password hashes, sessions and representative media on isolated SQLite and PostgreSQL databases.
- [ ] Switch only the disposable copies to matching candidate source via an explicit path; retain required feature flags, secrets and recorded migration files. Verify the read-only upgrade and migration plan before applying intended migrations.
- [ ] Confirm data, authorization, existing passwords and sessions survive; test admin login, CSRF, failed migration and rollback/recovery boundaries. Record candidate SHA and exact versions; never modify production data.
- [x] Keep the existing 0.1.2 regression suite in addition to the new 0.2.0 acceptance (PR #262; rerun on final candidate).

## Phase 1 acceptance reviewed (2026-11-24)

- #74 completed: relocated binary, hidden source resources, authentication and job enqueue on SQLite and PostgreSQL; Linux/Windows CI; all eight migration JSON files identical to v0.2.0. Actual Docker deployment remains #78/#94.
- #77 completed: direct strict native admin login, cookie-state and CSRF/origin matrix on SQLite and PostgreSQL; documented in admin-security.md.
- #19 closed as not planned: pre-Fexu naming aliases and database conversion were deliberately retired, not implemented. Published Fexu upgrades remain #92/#93.

## Production foundations

- [ ] #94: readiness, shutdown, redacted logging, least privilege, isolated backup/restore drills. PR #264 passed actual Compose HTTPS, runtime role, DB outage, normal SIGTERM exit, volume/session persistence and real PostgreSQL restore. The next slice adds stricter deployment checks and structured access-log regression coverage; these new results remain pending. Worker outage, media restore, checkout recovery and live LAN/NPM remain separate.
- [ ] #96: local and optional S3 storage lifecycle, authorization, quotas and recovery. First slice shares upload validation, rejects unsupported staging deadlines, preserves old files after retain failures and validates HTTPS S3 origins. #270 passed all 13 checks. #271 passed all 14 checks, including optional S3 network client, atomic envelope, conditional retain, TLS MinIO, dependency lock/MSRV and security. #272 passed explicit retain/delete race and persistent-container restart tests. Targeted fenced expiry reconciliation passed in #273. #274 passed deterministic stale ETag and interrupted marker recovery tests. #275 passed reference-aware reconciliation. #277 passed the opt-in durable reference ledger and both database runtime contracts. #278 passed the staged model transaction coordinator and both model-row contracts. #279 passed bounded enrolled orphan discovery and explicit retirement-before-delete. #280 passed reserved upload enrollment and backend collision contracts. #281 passed reserved model staging and transaction claims. #282 passed durable upload states and active-upload retirement protection. #283 passed bounded explicitly abandoned cleanup pages. #284 passed durable backend cleanup receipts. #285 passed unresolved upload discovery and explicit settled-write recovery. #286 passed atomic original upload intent journaling and mismatch rejection. #287 passed permanent S3 discard fencing. #288 passed targeted local residue reconciliation. #289 passed exclusive local writer slots and permanent discard requests. #290 passed explicit offline stale-slot recovery. #291 passed bounded resumable cleanup worker batches. #292 passed explicit persistent cleanup job registration and scheduling.  #293 passed transactional opt-in cleanup admission for detached committed media.  #294 passed per-save opt-in cleanup policy. #295 passed distributed owner admission budgets.  #296 passed per-ID charge journals and explicit settled quota release. #297 passed opt-in local fenced quota cleanup. #298 passed bounded local quota worker integration. #299 passed explicit fenced S3 quota release. #300 passed permanent fencing of ordinary abandoned S3 media. #301 passed atomic owner quota resizing. #302 passed read-only owner quota audit. #303 passed explicit verified historical quota journaling. #304 passed verified referenced legacy media adoption. #305 passed bounded legacy candidate discovery. #306 passed operator-guided migration workflow and shared runtime acceptance. #316 passed offline SQLite/local namespace restore. #317 passed PostgreSQL dump/restore with local media. #318 passed isolated SQLite/S3 current-object restore. #319 passed combined PostgreSQL/S3 current-object restore. #320 passed local writer subprocess termination and SQLite recovery. #321 passed PostgreSQL local writer subprocess recovery. #322 passed SQLite/S3 writer subprocess recovery after acknowledged publication. #323 passed PostgreSQL/S3 writer subprocess recovery. #324 passed opt-in transactional reserved media form adapter. #325 passed scoped generated model media update adapter. #326 passed transactional generated model media creation adapter. #327 passed scoped reference-aware model deletion adapter. #328 passed explicit derived model form media binding. #329 passed derived multipart media binding. Opt-in audited admin media updates passed in #336. Audited admin create and delete adapters passed in #337. Checked reserved media declarations and ordinary admin write boundaries passed all 19 checks in #338. Direct HTTP boundary regression coverage passed all 19 checks in #339. Pre-existing bulk draft and form draft regression coverage passed all 19 checks in #340. Native list-edit suppression and HTTP regression coverage passed all 19 checks in #341; automated remote release, physical inventory and production migration acceptance remain open; generated policy integration, real multi-process settlement acceptance, generated writer integration, quotas, outage and backup/restore remain follow-up work.
- [ ] #87/#88: #266 and #267 passed lease-expiry, attempt-budget, Unix SQLite process crash/restart/SIGTERM and PostgreSQL handler overlap acceptance. #268 passed all 13 checks, including Redis shared/outage tests on Rust 1.89 and security/lockfile verification. #269 passed all 13 checks, including connection reuse, same-handle restart, concurrent callers and both TLS trust cases. #88 closed; #87 remains open for remaining acceptance.
- [ ] #85/#172–174: opt-in OIDC, explicit account linking and mandatory negative/mock/browser tests.
- [ ] #86/#148: minimum reusable-app and locale contracts with runnable examples.
- [ ] #80/#84/#91: acceptance of existing admin/forms and clean-room CLI workflow.

## Final release gates

- [ ] Review all remaining milestone issues and explicitly defer unfinished scope; do not equate an implementation with complete acceptance.
- [ ] Update the upgrade manual, README, changelog, API documentation and tagged-version documentation plan. Verify examples and distinguish development from registry availability.
- [ ] Coordinate all packages at final stable 0.3.0 and run the existing tokenless release preflight plus the complete CI on the final SHA. The stable-only publication planner remains unchanged.
- [ ] Obtain explicit maintainer approval before creating or publishing a release. Preserve the v0.2.0 tag. No release/tag is created by this plan.

See [roadmap](roadmap.md), [release policy](crates-io-release.md) and [documentation maintenance](documentation-maintenance.md).

Security gate (2026-12-08): Cargo audit reported RUSTSEC-2026-0649, RUSTSEC-2026-0650 and RUSTSEC-2026-0659 in `serde_json` 1.0.154. The development workspace minimum and lockfile are updated to 1.0.157; locked builds, MSRV and audit passed all 19 checks in #341. No advisory exemption or published release is implied.

Dependency maintenance: replace yanked `sha2` 0.11.2 and `pin-project-lite` 0.2.17 with 0.11.3 and 0.2.19. Registry metadata confirms unchanged normal dependency requirements and Rust minimums within 1.89. All 19 checks passed in #342, including locked builds, MSRV and audit; the remaining unmaintained dependency warnings require separate review.

Reserved-media model-list create links now use the same gate as the native create route. Ordinary model creation remains available; shared HTTP rendering regression passed all 19 checks in #343.

Reserved-media relation-popup write controls now use the native write gate; ordinary targets retain their controls and read links remain permission-based. Shared SQLite/PostgreSQL HTML regression passed all 19 checks in #344.

Related-table and inline create affordances now use the native write gate. Configured related tables retain read links to reserved-media children but omit their create link. Shared SQLite/PostgreSQL rendering regression passed all 19 checks in #345; native media upload widgets remain open.

Configured reserved admin adapters require an exact declared media field set for create/update plans and delete projections before staging or starting a transaction. Undeclared legacy adapter callers retain their existing contract. Shared negative and positive regression coverage passed all 19 checks in #346; caller-supplied projections must still be truthful.

Configured admin adapters additionally compare stored UUID columns with previous/proposed media bindings inside the transaction. Missing columns, non-UUID values and mismatches fail closed. Shared rollback regressions passed all 19 checks in #347; namespace ownership and independent writers remain caller responsibilities.

Optional `ModelAdmin::reserved_media_owner` binds the declared media fields to a distinct non-null UUID row column, checked at configuration and registry sealing. Explicit admin adapters verify the owner against present previous/proposed media bindings inside the transaction. Existing configurations without the owner column retain their contract. Shared rollback coverage passed all 19 checks in #348; physical namespace identity, independent writers and native widgets remain open.

Pages publication reliability: check the exact uploaded artifact ID via the run-artifact API before deployment, with bounded retries. All 19 checks passed in #349; the live Pages deployment also succeeded on main after the artifact visibility check. No release or crate publication is triggered.

Reserved staging records the configured storage destination in memory and checks it before either commit path. Built-in local roots use canonical paths; S3 uses the normalized endpoint and bucket. Unknown custom destinations retain the legacy contract when both sides are unknown. Shared SQLite/PostgreSQL local mismatch regressions passed all 19 checks in #350. This is not a durable ledger binding, physical identity proof or cleanup guard.

Explicit `ReferenceLedger::bind_storage` records one configured destination in an initialized ledger without automatic adoption or rebinding. Reserved staging and commit verify the durable binding; unbound initialized ledgers retain their caller-managed contract. Shared SQLite/PostgreSQL binding and wrong-root regressions passed all 19 checks in #351. Existing installations must run explicit initialization before using the updated reserved paths; first binding requires offline reconciliation. At the #351 boundary, cleanup and other storage operations were not yet guarded by this binding.

Ledger cleanup entry points now verify the configured durable destination before retirement, receipt handling, storage I/O or quota release. Both bounded worker paths reject a mismatched destination even for an empty page. Shared SQLite/PostgreSQL wrong-root and successful original-root cleanup regressions are pending CI. Unresolved-upload recovery, legacy adoption and standalone raw storage operations remain outside this guard.
