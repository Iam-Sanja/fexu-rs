# Fexu roadmap

[Documentation](index.md) · [Capability matrix](django-capability-matrix.md) · [Release process](crates-io-release.md) · [GitHub issues](https://github.com/Iam-Sanja/fexu-rs/issues)

**Updated 2026-12-23. Reviewed baseline `a38de41`.** Fexu remains experimental. Milestones describe scope and carry no release date or production guarantee.

## Current releases and version policy

- **Latest published: [v0.2.0](https://github.com/Iam-Sanja/fexu-rs/releases/tag/v0.2.0)** (2026-11-23). All 16 crates published via the [successful release workflow](https://github.com/Iam-Sanja/fexu-rs/actions/runs/45090038609), with CI and the [release preflight](https://github.com/Iam-Sanja/fexu-rs/actions/runs/45086997959).
- **Previous: [v0.1.2](https://github.com/Iam-Sanja/fexu-rs/releases/tag/v0.1.2)**. See the [upgrade guide](../manual/how-to/upgrade-0.1.2-to-0.2.md).
- **Next planned: v0.3.0.** No release tag, registry packages or date yet.
- **Development:** Workspace source is coordinated at `0.3.0-dev.1` (unpublished). Registry scaffolding remains pinned to 0.2.0; use `--fexu-path` for development. The version change requires locked cross-platform CI. No release tag or registry publication is implied.
- Old engineering milestone labels (for example `v0.13`) are not Cargo release tags.

## v0.3.0 dependency modernization

- [Dependabot #237](https://github.com/Iam-Sanja/fexu-rs/pull/237) upgraded the SHA-pinned `actions/setup-python` action to 7.1.0 (merged).
- `rusqlite` 0.43 integrated and tested through [PR #256](https://github.com/Iam-Sanja/fexu-rs/pull/256); Dependabot #238 closed.
- Argon2 0.6 integrated through [PR #257](https://github.com/Iam-Sanja/fexu-rs/pull/257); SQLx 0.9.1 (core and PostgreSQL) through [PR #258](https://github.com/Iam-Sanja/fexu-rs/pull/258). Both passed required CI. Dependabot #240/#241/#242 closed.
- SeaQuery 1.0.2 merged in [PR #259](https://github.com/Iam-Sanja/fexu-rs/pull/259); Dependabot #239 closed as superseded. Linux, Windows, MSRV 1.89, PostgreSQL, browser, published 0.1.2 upgrade, security and documentation checks passed on the PR.
- Dependency updates on GitHub are not new published Fexu versions. Keep all 16 framework crates, internal requirements, lockfile and documentation coordinated; keep registry scaffolding on the latest published version.

## What v0.2.0 delivered

- 16 coordinated crates: CLI, models, SQLite/PostgreSQL, migrations, APIs, authentication, native admin, forms, storage, mail and jobs.
- Published 0.1.2 consumer upgrade validation on SQLite and PostgreSQL, including fullstack data, auth and session continuity.
- Cross-platform CI, release preflight, security and documentation reviews. These do not constitute a production-readiness certification.

## Capability baseline from v0.2.0

| Area | Implemented source capabilities | Important limits |
| --- | --- | --- |
| Data | `FexuModel`, typed repositories, SeaQuery SQL, SQLite via bundled rusqlite 0.42, PostgreSQL via SQLx 0.8.6, explicit relationships and query scopes | Not unrestricted Django QuerySets; safe empty `IN` behavior and explicit query completeness were addressed under closed [#143](https://github.com/Iam-Sanja/fexu-rs/issues/143) and [#144](https://github.com/Iam-Sanja/fexu-rs/issues/144), and remain regression-tested |
| Migrations | Versioned app/framework migrations, guarded destructive operations, drift planning, SQLite rebuild protections | The original migration contract in [#83](https://github.com/Iam-Sanja/fexu-rs/issues/83) is complete; upgrades to 0.2.0 were covered in release acceptance |
| HTTP/API | Axum routing, model CRUD, model-derived OpenAPI 3.1, cursor lists, HTML views | Explicit authentication and policy configuration is still required; not every Django-style view is implemented |
| Auth | Argon2id, sessions, role/object permissions, CSRF for protected browser routes, TOTP and password reset | Published v0.2.0 has no OIDC sign-in. See the [development setup](auth-providers.md#enable-oidc). |
| Native admin | Server-rendered Axum/Tera CRUD, filters, actions, bulk workflows, scoped paginated relation pickers, inlines | No React dependency for basic admin; full browser/accessibility acceptance is still tracked by [#80](https://github.com/Iam-Sanja/fexu-rs/issues/80) |
| Forms and media | Standalone/model forms, contracts, custom widgets, relation fields, formsets, multipart media fields and staged storage lifecycle | End-to-end acceptance remains tracked by [#84](https://github.com/Iam-Sanja/fexu-rs/issues/84); DB and filesystem do **not** share an atomic transaction; optional S3 network client exists in development source; production lifecycle acceptance remains open |
| Services/tooling | Project/app CLI, developer diagnostics, local cache, mail, persistent jobs, local storage | Shared cache, remote storage and multi-instance worker guarantees remain scoped future work |


## Next: v0.3.0 — production foundations

See the [0.3.0 acceptance plan](release-candidate-0.3.md) for release gates.

**Goal:** optional services and operational reliability appropriate for more demanding deployments, with evidence-based limits.

- **Storage [#96](https://github.com/Iam-Sanja/fexu-rs/issues/96):** backend-neutral local/S3-compatible implementation, authorization, quotas, orphan cleanup, user deletion and media corruption/restore tests. Per-ID settled quota release passed in #296; opt-in local fenced quota cleanup passed in #297. Bounded local quota worker integration passed in #298. Explicit fenced S3 quota release passed in #299. Permanent fencing of ordinary abandoned S3 media passed in #300. Atomic owner quota resizing passed in #301. Read-only owner quota audit passed in #302. Explicit verified historical quota journaling passed in #303. Verified referenced legacy media adoption passed in #304. Bounded owner-scoped legacy candidate discovery passed in #305. Operator-guided migration workflow and shared runtime acceptance passed in #306. Offline SQLite/local namespace restore drill passed in #316. Real PostgreSQL dump/restore with local media namespace passed in #317. Isolated SQLite/S3 current-object restore drill passed in #318. Combined PostgreSQL/S3 current-object restore passed in #319. Local writer subprocess termination and SQLite recovery passed in #320. PostgreSQL local writer subprocess recovery passed in #321. SQLite/S3 writer subprocess recovery after acknowledged publication passed in #322. PostgreSQL/S3 writer subprocess recovery passed in #323. Opt-in transactional reserved media form adapter passed in #324. Scoped generated model media update adapter passed in #325. Transactional generated model media creation adapter passed in #326. Scoped reference-aware model deletion adapter passed in #327. Explicit derived model form media binding passed in #328. Derived multipart media binding passed in #329. Opt-in audited admin media updates passed in #336. Audited admin create and delete adapters passed in #337. Checked reserved media declarations and ordinary admin write boundaries passed all 19 checks in #338. Direct HTTP boundary regression coverage passed all 19 checks in #339. Pre-existing bulk draft and form draft regression coverage passed all 19 checks in #340. Native list-edit suppression and HTTP regression coverage passed all 19 checks in #341. The 0.2.0 upgrade matrix now includes a linked local attachment fixture for SQLite and PostgreSQL. Cross-version S3, automated remote release, physical inventory, version-history recovery and production acceptance remain open. Full image decoding and malware scanning must not be claimed unless actually integrated.

- **Identity [#85](https://github.com/Iam-Sanja/fexu-rs/issues/85).** [#445](https://github.com/Iam-Sanja/fexu-rs/pull/445) closed #172 and #173 with signed SQLite and PostgreSQL tests. [#446](https://github.com/Iam-Sanja/fexu-rs/pull/446) closed #174 with [Chromium acceptance](auth-oidc-contract.md#browser-acceptance). [#447](https://github.com/Iam-Sanja/fexu-rs/pull/447) merged the optional browser router, reviewed linking and working example. [#448](https://github.com/Iam-Sanja/fexu-rs/pull/448) closed #85. The [HTTP lifecycle tests](auth-oidc-contract.md#http-session-lifecycle) cover logout during token exchange, privilege isolation, recovery and rollback on both databases. A real-provider staging run remains part of [release acceptance](release-candidate-0.3.md#production-foundations).
- **Runtime [#87](https://github.com/Iam-Sanja/fexu-rs/issues/87), [#88](https://github.com/Iam-Sanja/fexu-rs/issues/88):** scoped worker acceptance and shared-cache contracts completed; production gates remain independent.
- **Reusable apps [#86](https://github.com/Iam-Sanja/fexu-rs/issues/86):** compile-time-compatible versioned app distribution and upgrade lifecycle.
- **Operations [#94](https://github.com/Iam-Sanja/fexu-rs/issues/94).** [#449](https://github.com/Iam-Sanja/fexu-rs/pull/449) separated [deployment checks](cli-doctor.md#deployment-mode) from project commands and Cargo. [#450](https://github.com/Iam-Sanja/fexu-rs/pull/450) added optional [polling evidence](workers.md#polling-evidence). [#451](https://github.com/Iam-Sanja/fexu-rs/pull/451) verified [worker replacement and backlog recovery](deployment.md#worker-outage-drill) in isolated Compose CI. [#452](https://github.com/Iam-Sanja/fexu-rs/pull/452) verified a [paired database and media restore](deployment.md#database-and-media-restore). [#453](https://github.com/Iam-Sanja/fexu-rs/pull/453) verified [rollback before commit](deployment.md#interrupted-orders) in Myshop. [#454](https://github.com/Iam-Sanja/fexu-rs/pull/454) made [form drafts](admin-form-drafts.md#retrying-a-save) single-use on commit. [#455](https://github.com/Iam-Sanja/fexu-rs/pull/455) covers creates without a draft and [opt-in admin API retries](admin-backend.md#retrying-a-create), including concurrent requests and recovery from backup. Remaining work includes staging verification of supervision and backups, observability, real-provider staging and end-to-end storefront checkout recovery.
- **Localization [#148](https://github.com/Iam-Sanja/fexu-rs/issues/148):** bundled reviewed locale catalogs and opt-in translatable application labels/records, delivered in safe increments. Development source honors weighted English/German browser preferences in the native admin and built-in HTML views, and uses English for admin widget configuration diagnostics without adding new catalogs.

Each workstream needs its own API, security and multi-backend review. The release gates are operations (#94), cross-backend acceptance (#93), and upgrade acceptance from published 0.2.0 (#92), including separate API-template migration coverage on SQLite and PostgreSQL. Prioritize local/S3 storage, worker reliability, optional shared cache, OIDC with its mandatory security tests, a minimal reusable-app contract and English-first locale foundations. Defer general multilingual stored records ([#193](https://github.com/Iam-Sanja/fexu-rs/issues/193); the [Northline pilot](record-content-translations.md) verifies companion storage and explicit fallback in the opt-in Board example, not an admin editor), broader ORM/admin API expansion and optional distributed auth limiting (#175) to v0.4.0; comparative benchmarks (#95) target v0.5.0. These are planning targets, not shipped features. See [issue backlog](https://github.com/Iam-Sanja/fexu-rs/issues) and [milestones](https://github.com/Iam-Sanja/fexu-rs/milestones). **v0.3.0 is not automatically production-certified.** Unmet commitments can be deferred explicitly or block that release after maintainers reassess scope.

### Milestone review on 2026-12-23

After [#459](https://github.com/Iam-Sanja/fexu-rs/pull/459) merged, 19 issues remained open. The [keyboard retry](admin-form-drafts.md#keyboard-retry-in-chromium) and admin relation checks for #80 and #93 now run on SQLite and [disposable PostgreSQL](admin-form-drafts.md#run-the-postgresql-browser-check). The [Compose Chromium check](deployment.md#browser-checks-through-caddy) covers login, cookie flags and the origin port for #78 and #93. The [auth policy test](deployment.md#proxy-trust-and-public-origins) separates proxy peer trust from the origin allowlist. The [direct HTTP drill](../deploy/README.md#direct-http-on-a-virtual-lan) covers the remaining #78 scenario on a virtual LAN. Closing #78 leaves nine v0.3.0 issues and 18 overall. Physical network checks, staging proxy acceptance, screen-reader testing and staging recovery (#94) remain separate. Counts exclude pull requests.

| Milestone | Open issues | Scope |
| --- | ---: | --- |
| [v0.3.0](https://github.com/Iam-Sanja/fexu-rs/milestone/1) | 10 | Deployment and recovery, proxy checks, storage, upgrades, apps, forms, admin, CLI and locales |
| [v0.4.0](https://github.com/Iam-Sanja/fexu-rs/milestone/2) | 7 | Optional distributed auth controls (#175), multilingual records, ORM, admin and web utilities |
| [v0.5.0](https://github.com/Iam-Sanja/fexu-rs/milestone/3) | 1 | Reproducible cross-framework scorecard (#95) |
| [v1.0.0](https://github.com/Iam-Sanja/fexu-rs/milestone/4) | 1 | Django capability tracker (#58) |

## Independent longer-term tracks

- Full Django-oriented capability and admin comparison: [#58](https://github.com/Iam-Sanja/fexu-rs/issues/58), [#70](https://github.com/Iam-Sanja/fexu-rs/issues/70).
- Cross-framework application/benchmark scorecard versus Runique, Cot and Loco: [#95](https://github.com/Iam-Sanja/fexu-rs/issues/95). The current benchmark baseline covers **Fexu only**, not comparative performance.
- Optional advanced ORM and typed admin configuration: [#64](https://github.com/Iam-Sanja/fexu-rs/issues/64), [#79](https://github.com/Iam-Sanja/fexu-rs/issues/79), [#81](https://github.com/Iam-Sanja/fexu-rs/issues/81), [#82](https://github.com/Iam-Sanja/fexu-rs/issues/82). Evaluate each acceptance criterion independently; do not equate an implemented subset with a closed issue.

## Maintaining this roadmap and documentation

1. Update the **reviewed commit/date** alongside verified changes; use live GitHub issues and CI as the acceptance evidence.
2. Distinguish `published`, `on main but unreleased`, `partially verified` and `planned`.
3. Keep historical branch/test/feature milestone records dated rather than silently rewriting them as current execution evidence.
4. Do not close an issue solely because a PR was merged; check its full acceptance criteria.
5. Publishing a GitHub Release can trigger the [Trusted Publishing workflow](crates-io-release.md). Do not create a release or tag as a routine documentation operation.

## Ongoing PR requirements

- Update relevant `manual/` pages **in the same PR** as user-facing code changes. Update `README.md` for changed capabilities/quickstarts, or explicitly justify no impact in the PR.
- Update `CHANGELOG.md` and the roadmap when features are added, removed, fixed, deferred or verified. Do not mark future work shipped until tested and merged.
- Coordinate all 16 workspace crate versions, internal dependencies, lockfile and generator dependency pins on every version change; running code on GitHub does not imply that prerelease crates were published.
- GitHub Pages tracks the current `main` manual after relevant docs merges; the immutable `v0.2.0` manual remains in the release tag.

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

Ledger cleanup entry points now verify the configured durable destination before retirement, receipt handling, storage I/O or quota release. Both bounded worker paths reject a mismatched destination even for an empty page. Shared SQLite/PostgreSQL wrong-root and successful original-root cleanup regressions passed all 19 checks in #352. At the #352 boundary, recovery, legacy adoption and standalone raw storage operations remained outside this guard.

Bound ledger recovery and legacy quota adoption now verify the persisted destination before inspecting unresolved uploads, recovering settled writes, requesting local/S3 discard fences or reading legacy bytes. Settled-upload recovery inherits the inspection guard. Shared SQLite/PostgreSQL wrong-root regression coverage passed all 19 checks in #353; it exercises local entry points on a staged candidate. Raw storage and storage-independent ledger operations remain caller-managed, and configured identity is not proof of physical identity.

Security audit on main after #352 (run 48548959995) reported five vulnerabilities in lettre 0.11.24 (RUSTSEC-2026-0665 through RUSTSEC-2026-0669), all requiring >=0.11.26. The #353 branch raises the mail dependency floor and locks email-encoding 0.4.4; registry checksums and Rust 1.85 minimum verified against the crates.io index. Cargo resolution, tests and audit passed all 19 checks in #353. No advisory exemptions. Yanked serde, serde_core and serde_derive 1.0.229 are additional allowed warnings requiring separate maintenance review.

Replace the three yanked Serde-family 1.0.229 releases with 1.0.230, using verified registry checksums and unchanged normal dependency and feature sets. The new family requires Rust 1.71, below workspace MSRV 1.89. All 19 checks passed in #354; the audit reports four informational unmaintained warnings and no yanked warnings.

Remaining dependency maintenance: see [dependency maintenance assessment](security/unmaintained-dependencies.md) for verified dependency paths, upstream constraints and migration acceptance criteria. No patched release exists for these four informational advisories. Evaluate a Jiff-based civil-time slice separately from the public temporal API and SQL adapter migration; Tera 2 and object_store compatibility require independent review. Do not remove timezone, template or S3 functionality merely to eliminate warning counts.

The dependency assessment passed all 19 checks in #355. A test-only Jiff 1.1.1 parity matrix now compares civil-time conversion against Chrono, including gaps, folds, fractional seconds, non-hour offsets and a skipped calendar day. Bundled timezone data is selected without system timezone discovery. PR #356 passed its parity test and all 14 retrieved CI jobs; production behavior, public Chrono types and all four unmaintained dependency paths remain unchanged.

Development dependency maintenance: Redis client 1.8.4 (optional TLS backend), notify 9.0.0 (CLI watch tooling), and setup-node 7.2.0 (CI only, Node 22 unchanged). These updates do not change published v0.2.0 or public configuration. PR #357 passed all 14 retrieved CI jobs and was merged.

The next civil-time migration slice promotes Jiff 1.1.1 to a core runtime dependency and compares its result with the existing Chrono resolver before returning it. Chrono remains authoritative on differences, unsupported dates, leap seconds and zone lookup failures. The public Copy zone type, exact IANA names, input syntax and formatting remain unchanged. The parity matrix adds a pre-epoch fractional timestamp (24 cases total). This guarded transition passed all four workflows in #358; Chrono-TZ remains in the graph.

The reverse civil-time migration evaluation checks nine fixed UTC-to-local examples against both Jiff and the existing display path, including both sides of Berlin and Lord Howe overlaps, a spring transition, the Apia date skip, a quarter-hour offset and pre-epoch nanoseconds. It also checks local-to-UTC round trips with explicit folds. The matrix passed all 14 retrieved CI jobs in #368 before the guarded formatter change.

PR #368 passed all 14 retrieved CI jobs and verified nine reverse conversion fixtures. The next slice adds guarded Jiff runtime display for configured IANA zones, checking canonical local text and fold against Chrono and retaining the legacy result on divergence or unsupported input. UTC and public types are unchanged. The reverse matrix now exercises the actual Jiff display helper independently; an additional leap-second display fallback regression is included. PR #369 passed all 14 retrieved CI jobs; Chrono-TZ removal is not claimed.

PR #369 passed all 14 retrieved CI jobs and merged guarded runtime display. Before removing the direct chrono-tz dependency, the next acceptance slice inventories every legacy zone name and compares six historical/current/future UTC samples per non-UTC zone, with all three local fold choices. Missing Jiff names and display differences are reported, not silently treated as equivalence; public guarded outcomes must still match Chrono. Separate tests preserve exact names, aliases, Copy semantics and legacy dates outside the Jiff range. This is sampled evidence, not exhaustive transition equivalence. No dependency removal or behavior change; #370 passed all 14 retrieved CI jobs.

PR #370 passed all 14 retrieved CI jobs, including the legacy-zone inventory and range boundaries. Its successful test output was captured by the Rust harness, so the actual differences were not visible. The next acceptance slice explicitly runs the locked inventory with --nocapture in the existing Linux CI job and reports missing zone names, direct Jiff display differences and direct Jiff parsing differences (including fold choice) separately. Guarded public outcomes still must match Chrono. These are bounded samples, not exhaustive equivalence. The report must be reviewed before selecting a replacement policy; no runtime or dependency change is included.

PR #371 passed all 14 retrieved CI jobs after retrying a registry failure. Its Linux inventory compared 3,564 displays and 10,692 parse cases over 594 non-UTC legacy zone names: zero missing names, 21 display and 21 parsing differences (the same zone/time pairs, all parsing differences with no fold). Chrono remains authoritative. See the dependency assessment for the recorded evidence and migration decision.

The PostgreSQL 17/18 fixture job now explicitly downloads each image with up to three attempts (90 seconds per attempt; 5 and 10 second delays), then starts the container with --pull=never. Exhausted pulls fail the job; container startup, readiness and actual tests are not retried. Mock regression coverage checks first-attempt success, recovery after one/two failures and final failure. Other GitHub-managed service image pulls are unchanged. PR #372 passed all 14 retrieved CI jobs.

PR #372 passed all 14 retrieved CI jobs, including the mocked image-download retry contract and PostgreSQL 17/18 fixture tests. The next Jiff acceptance slice reports actual legacy and candidate local values and resolved instants for divergent samples and verifies candidate self-round-trips. The proposed migration contract retains legacy behavior until a reviewed timezone-rule and unsupported-range policy is adopted. No dependency removal or runtime change is claimed.

Development cron search now checks calendar fields before resolving timezone offsets and resolves the earlier Berlin fold without allocating a candidate vector. The UTC result is checked against the supported timestamp range. The existing five-field grammar, UTC/fixed/Berlin zone set, 366-day search limit, gap skipping, earlier-fold rule and at-least-once delivery remain unchanged. New regression tests cover sparse/impossible schedules, overlap boundaries and a fixed-offset UTC range boundary. PR #374 passed all 14 retrieved CI jobs.

PR #373 passed all 14 retrieved CI jobs. All 21 divergent Jiff display samples round-tripped under Jiff's own rules. Actual examples: America/Asuncion at 2026-07-15 12:00 UTC displays 08:00 with legacy rules and 09:00 with Jiff; Africa/Casablanca at 2050-07-15 12:00 UTC displays 13:00 versus 12:00. Legacy behavior remains authoritative. Further dependency cutover requires an explicit reviewed compatibility policy; prioritize remaining functional v0.3.0 acceptance work meanwhile.

Development worker registry captures the validated handler timeout once at registration and reuses it for lease sizing and execution. A stateful handler can no longer change its timeout after validation or between claim and execution. A regression test uses a handler that would otherwise return 900 seconds after its initial valid timeout. Existing timeout limits, delivery semantics and public signatures are unchanged. PR #380 passed all 14 retrieved CI jobs.

PR #380 passed all 14 retrieved CI jobs; registered handler timeouts are now fixed at their validated value. The next maintenance slice combines the reviewed Dependabot updates #375 (SHA-pinned Rust action), #376 (clap 4.6.10, builder 4.6.10, derive 4.6.9), #377 (ctrlc 3.5.4) and #379 (rustls 0.23.48). Their individual CI and audit passed but documentation gates failed. Preserve the existing unrelated Windows dependency resolutions, MSRV 1.89 and explicit TLS feature selection; combined locked CI passed in #381. #378 (aes-gcm 0.11.1) is excluded because its CI reports E0599 for generate_nonce; migration requires dedicated API and existing ciphertext compatibility tests. No release or advisory removal claimed.

CI infrastructure: #381 encountered a recurring HTTP 403 from the unrelated Microsoft APT repository during PostgreSQL client installation. The Ubuntu 24.04 CI jobs now restrict those APT commands to the signed Ubuntu archive sources, without disabling signature checks or changing the runner's configured repositories. Ubuntu archive failures remain fatal. PR #381 passed all 14 retrieved CI jobs.

PR #381 passed all 14 retrieved CI jobs, including the signed Ubuntu-only PostgreSQL client setup. Superseded #375, #376, #377 and #379 are closed. The next development slice upgrades AES-GCM to 0.11.1, preserving AES-256-GCM, 96-bit random nonces, user UUID associated data, hexadecimal ciphertext/tag and legacy/v2 nonce formats. The existing OS randomness API supplies the nonce and fails closed on entropy failure; malformed nonce lengths are rejected before decryption. An independent fixed ciphertext fixture checks both stored formats and rejection of invalid user/nonce/ciphertext. No key rotation, database migration or MFA reset is intended. PR #382 passed all 14 retrieved CI jobs; #378 is closed as superseded.

PR #382 passed all 14 retrieved CI jobs, including the fixed AES-GCM wire-format fixture and existing MFA tests. Its test-only CodeQL finding #230 was reviewed and resolved; Dependabot #378 is closed as superseded. No production security exception or key rotation is introduced.

Development worker lease sizing rounds fractional handler timeouts up to whole seconds before adding the existing five-second margin. A shared SQLite/PostgreSQL regression verifies that a 1.5-second handler receives a seven-second lease at minimum configuration, sets the stop flag during execution, completes its claimed job and leaves the next job pending with zero attempts. The PostgreSQL check runs inside the existing required database contract. This regression checks cooperative stopping; PR #383 passed all 14 retrieved CI jobs.

PR #383 passed all 14 retrieved CI jobs. Its Linux logs also confirm that the pre-existing SQLite worker subprocess test passed: abrupt termination, lease recovery by a new worker, SIGTERM drain and a pending successor. The next development slice reuses that process contract against an isolated disposable PostgreSQL database and adds an explicit required CI invocation. It verifies a new lease token and owner, the second attempt succeeding and the following job staying pending. The existing SQLite coverage remains. Actual process recovery is Unix-only; Windows continues to exercise cooperative shutdown. PR #384 passed all 14 retrieved CI jobs, including both subprocess recovery tests.

Worker acceptance #87 is closed for the documented v0.3 scope. Final #384 CI passed all 14 jobs; Linux and PostgreSQL logs explicitly confirm both real Unix subprocess recovery tests. Standalone project worker, bounded retries/dead letters, idempotency, transactional enqueue, UTC/fixed/Berlin cron and cross-backend recovery are covered. At-least-once delivery remains; general IANA cron, real Windows signal tests and production deployment gates are not implied.
