# Fexu

**Build model-driven web applications in Rust.**

Fexu is a Django-inspired, **experimental** web framework on **Axum**, **Tera**, **SeaQuery**, **rusqlite** (SQLite), and **SQLx PostgreSQL**. You define typed models, run versioned migrations, choose SQLite or PostgreSQL, and ship a server-rendered admin without a separate JavaScript admin build.

[![Rust CI](https://github.com/Iam-Sanja/fexu-rs/actions/workflows/ci.yml/badge.svg)](https://github.com/Iam-Sanja/fexu-rs/actions/workflows/ci.yml)
[![Security audit](https://github.com/Iam-Sanja/fexu-rs/actions/workflows/security.yml/badge.svg)](https://github.com/Iam-Sanja/fexu-rs/actions/workflows/security.yml)
![Rust](https://img.shields.io/badge/language-Rust-CE422B?logo=rust&logoColor=white)
![License: MIT](https://img.shields.io/badge/license-MIT-blue)
![Status: experimental](https://img.shields.io/badge/status-experimental-orange)
![MSRV: 1.89](https://img.shields.io/badge/MSRV-1.89-informational)
![Workspace: 16 crates](https://img.shields.io/badge/workspace-16%20crates-informational)

[**Quick start**](#quick-start) · [**Features**](#features) · [**Install**](#install-fexu-020) · [**Roadmap 0.3.0**](docs/roadmap.md) · [**Upgrade from 0.1.2**](#upgrade-from-012) · [**Documentation**](https://iam-sanja.github.io/fexu-rs/) · [**Contributing**](#contributing) · [**License**](#license)

> [!IMPORTANT]
> **Latest published release: Fexu 0.2.0.** All 16 crates were released together. Fexu remains experimental and is not declared production-ready. **Next milestone: v0.3.0** ([roadmap](docs/roadmap.md)); planned features are not yet included in v0.2.0. Development changes and their documentation are reviewed together. The development workspace uses `0.3.0-dev.1` (unpublished). The development dependency floor for `serde_json` is 1.0.157 to address RUSTSEC-2026-0649, RUSTSEC-2026-0650 and RUSTSEC-2026-0659; all 19 PR checks passed in #341. Development dependency maintenance also replaces yanked sha2 and pin-project-lite versions (all 19 checks passed in #342). The development source includes the merged SeaQuery, SQLx, rusqlite and Argon2 upgrades for v0.3.0; these are not part of published v0.2.0. Optional standalone Redis and private S3 backends are also development-only; local storage and in-process cache remain the defaults. See the [storage guide](manual/topics/storage.md) for lifecycle, the opt-in reference ledger, reference-aware model save, explicit orphan reconciliation, reserved uploads, reserved model staging, durable upload states, bounded abandoned cleanup, durable cleanup receipts, unresolved upload recovery, original upload intent journaling, permanent S3 discard fencing, targeted local residue reconciliation, exclusive local writer slots, offline stale-slot recovery, bounded cleanup worker batches, explicitly registered persistent cleanup jobs, transactional detached-media cleanup admission, opt-in per-save cleanup policy, distributed owner admission budgets, explicit settled quota release, opt-in fenced local quota cleanup, bounded local quota cleanup jobs, explicit S3 fenced quota release, permanent abandoned S3 fencing, atomic owner quota resizing, read-only quota auditing, explicit historical quota journaling, verified legacy media quota adoption, bounded legacy candidate discovery, operator-guided legacy migration, offline SQLite and PostgreSQL local storage restore guidance, isolated SQLite and PostgreSQL S3 restore guidance, SQLite and PostgreSQL local writer process-crash recovery, SQLite and PostgreSQL S3 writer process-crash recovery, opt-in transactional reserved form saves, scoped generated model media updates, transactional generated model media creation and deletion, explicit derived model form media and multipart binding, opt-in audited admin media create, update and delete adapters and checked reserved media write boundaries with authenticated SQLite/PostgreSQL HTTP regression coverage and disabled native list editing, creation links, relation-popup write controls and related-table create links, exact declared media field, stored UUID and optional row-owner checks in explicit admin adapters (all 19 checks passed in #348), reserved staging/commit destination checks and optional durable ledger destination binding and cleanup/recovery destination checks, and deployment limitations.

Read-only OIDC identity HTML page (unreleased, PR #436 merged after successful CI): `GET /auth/oidc/identities` uses the existing owner-bound live-session listing and optional UUID cursor. Issuer and subject are HTML-escaped; successful pages use no-store and a restrictive Content Security Policy. HTML unlink forms, remote login/MFA and complete browser acceptance remain pending.

HTML HTTP contract tests (PR #437 merged after successful CI): shared SQLite/PostgreSQL tests exercise the mounted identity page, account isolation, unauthenticated rejection, no-store and Content Security Policy headers.

HTML unlink forms (unreleased, PR #438 merged after successful CI): the identity page posts to `/auth/oidc/identities/unlink` with session CSRF, password, optional TOTP and explicit confirmation. The handler uses existing reauthentication and owner-bound last-login protection, then redirects to the listing on success. CSP restricts form submission to the same origin. Shared backend tests reject missing CSRF and absent affirmative confirmation; positive browser acceptance and remote login/MFA remain pending.

HTML unlink HTTP acceptance (PR #439 merged after successful CI): shared SQLite/PostgreSQL tests submit valid password and CSRF form data, reject foreign link removal, verify HTTP 303 redirect and no-store, and confirm persisted removal of only the owned identity. Real browser and remote login/MFA acceptance remain pending.

Reauthentication grants now issue nonce-bound v3 proofs to prevent same-second collisions; existing v1/v2 proofs remain verifiable until expiry. Single-use enforcement and the five-minute lifetime remain unchanged (PR #439 merged after successful CI).

Verified callback identity resolution (PR #440 merged after successful CI): internal callback claims can resolve an existing active local user by exact issuer and subject, rejecting expired claims and nil anonymous-session IDs. This is only a lookup, not a session grant; live anonymous-session binding, transactional link recheck, MFA and public remote login remain pending.

Live callback browser binding (PR #441 merged after successful CI): internal GET resolution reauthenticates the anonymous browser cookie and requires its session ID to match the verified callback. Shared SQLite/PostgreSQL tests cover successful lookup, missing cookie, wrong method, mismatched session and expired claims. No session is issued; transactional recheck and MFA remain pending.

Private callback session transaction (PR #442 merged after successful CI): recheck the active user and exact link under a user lock, consume the live anonymous cookie once, and issue a fresh local session atomically. Confirmed TOTP accounts are rejected until MFA challenge integration. Shared database tests cover fresh session and replay rejection. Public remote login remains disabled.

Private OIDC MFA challenge (CI pending): confirmed TOTP accounts now receive a hashed, expiring login challenge instead of a session, in the same transaction that consumes the anonymous browser. Shared database tests cover challenge persistence and rejection as a session token. Remote-specific MFA completion, link recheck and public routes remain pending.

## Features

| Area | What Fexu provides |
|---|---|
| **Models & ORM** | `#[derive(FexuModel)]`, validation, repositories, SeaQuery SQL, SQLite + PostgreSQL |
| **Migrations** | JSON migration plans, checksums, guarded SQLite rebuilds, `migrate plan` / `migrate up` / `migrate down` |
| **HTTP & API** | Axum apps, generated CRUD, OpenAPI + Swagger UI, problem+json errors |
| **Auth** | Argon2id passwords, server-side sessions, login CSRF, roles and permissions |
| **Admin** | Native Tera admin for registered models, filters, actions, relation pickers |
| **Apps** | Forms, static files, storage/uploads, mail outbox, persistent jobs + cron worker |
| **CLI** | `fexu new`, `generate`, `migrate`, `admin`, `dev`, `worker`, `doctor`, `check` |

Documented limits: public model routes must be opted in; admin and API CSRF policies depend on configuration; production HTTPS, proxy trust, and cookie flags need explicit setup. See [security](docs/security.md) and [deployment](manual/how-to/deployment.md).

## Workspace crates (16)

Fexu ships as a **16-crate workspace**. Each row links to the crate source; its dynamic badge shows the **latest version actually available on crates.io**, independently of any future development version.

| Crate | Role | crates.io |
|---|---|---|
| [`fexu`](crates/fexu/) | Framework entry, `prelude`, app builder | [![crates.io](https://img.shields.io/crates/v/fexu.svg)](https://crates.io/crates/fexu) |
| [`fexu-cli`](crates/fexu-cli/) | `fexu` binary, scaffolding, migrations CLI | [![crates.io](https://img.shields.io/crates/v/fexu-cli.svg)](https://crates.io/crates/fexu-cli) |
| [`fexu-core`](crates/fexu-core/) | Model contracts, validation, query scopes | [![crates.io](https://img.shields.io/crates/v/fexu-core.svg)](https://crates.io/crates/fexu-core) |
| [`fexu-macros`](crates/fexu-macros/) | `FexuModel` / `FexuForm` derives | [![crates.io](https://img.shields.io/crates/v/fexu-macros.svg)](https://crates.io/crates/fexu-macros) |
| [`fexu-db`](crates/fexu-db/) | SQLite + PostgreSQL connections, repositories | [![crates.io](https://img.shields.io/crates/v/fexu-db.svg)](https://crates.io/crates/fexu-db) |
| [`fexu-migrations`](crates/fexu-migrations/) | Migration engine and project discovery | [![crates.io](https://img.shields.io/crates/v/fexu-migrations.svg)](https://crates.io/crates/fexu-migrations) |
| [`fexu-auth`](crates/fexu-auth/) | Users, sessions, CSRF, MFA, password reset | [![crates.io](https://img.shields.io/crates/v/fexu-auth.svg)](https://crates.io/crates/fexu-auth) |
| [`fexu-api`](crates/fexu-api/) | HTTP runtime, routes, OpenAPI | [![crates.io](https://img.shields.io/crates/v/fexu-api.svg)](https://crates.io/crates/fexu-api) |
| [`fexu-admin`](crates/fexu-admin/) | Server-rendered admin UI | [![crates.io](https://img.shields.io/crates/v/fexu-admin.svg)](https://crates.io/crates/fexu-admin) |
| [`fexu-forms`](crates/fexu-forms/) | Form binding and HTML widgets | [![crates.io](https://img.shields.io/crates/v/fexu-forms.svg)](https://crates.io/crates/fexu-forms) |
| [`fexu-static`](crates/fexu-static/) | Static file serving | [![crates.io](https://img.shields.io/crates/v/fexu-static.svg)](https://crates.io/crates/fexu-static) |
| [`fexu-storage`](crates/fexu-storage/) | Uploads and signed downloads | [![crates.io](https://img.shields.io/crates/v/fexu-storage.svg)](https://crates.io/crates/fexu-storage) |
| [`fexu-cache`](crates/fexu-cache/) | Typed in-memory caches | [![crates.io](https://img.shields.io/crates/v/fexu-cache.svg)](https://crates.io/crates/fexu-cache) |
| [`fexu-mail`](crates/fexu-mail/) | SMTP and outbox mail | [![crates.io](https://img.shields.io/crates/v/fexu-mail.svg)](https://crates.io/crates/fexu-mail) |
| [`fexu-jobs`](crates/fexu-jobs/) | Persistent jobs and cron worker | [![crates.io](https://img.shields.io/crates/v/fexu-jobs.svg)](https://crates.io/crates/fexu-jobs) |
| [`fexu-middleware`](crates/fexu-middleware/) | Security headers and request logging | [![crates.io](https://img.shields.io/crates/v/fexu-middleware.svg)](https://crates.io/crates/fexu-middleware) |

## Install Fexu 0.2.0

**Published CLI compatibility:** In a project generated by the published 0.2.0 CLI, check `src/project/mod.rs`: change `let database_url = settings.resolved_database_url();` to `let database_url = settings.resolved_database_url()?;` before compiling. The development generator emits the corrected form; see the [manual](https://iam-sanja.github.io/fexu-rs/getting-started/quickstart/).

**Requires Rust 1.89.0+** (MSRV). SQLite needs no extra server; PostgreSQL needs a disposable database for experiments.

### Install the published release

```bash
cargo install fexu-cli --version 0.2.0 --locked
fexu --version
fexu new project demo --template fullstack
cd demo
fexu migrate plan
fexu migrate up
fexu admin create-user --email admin@example.com --staff --superuser
fexu dev
```

Generated registry projects pin `fexu = "=0.2.0"` in `Cargo.toml`. To work with **unreleased development source**, clone the repository and install the CLI via `cargo install --path crates/fexu-cli --locked`, then create projects with `--fexu-path` pointing to that checkout. Development source may have a different prerelease version and must not be confused with published crates.io packages.

## Quick start

Try the in-repo **MyShop** example (source checkout):

```bash
cd fexu-rs
cargo run -p fexu-cli -- migrate up
cargo run -p myshop
```

```bash
curl http://127.0.0.1:3000/healthz
curl http://127.0.0.1:3000/api/v1/products
```

Default SQLite URL when `DATABASE_URL` is unset: `sqlite://db.sqlite3?mode=rwc` in the process working directory.

Full command walkthrough: [manual quickstart](manual/getting-started/quickstart.md) · [docs quickstart](docs/quickstart.md).

## A model in Rust

```rust
use fexu::prelude::*;

#[derive(FexuModel, fexu::serde::Serialize, fexu::serde::Deserialize)]
#[fexu(table = "products", api = "/api/v1/products", allow_anonymous = true)]
pub struct Product {
    #[field(primary_key, auto)]
    pub id: Uuid,
    #[field(required, index, min_length = 3, max_length = 150)]
    pub name: String,
    #[field(min = 0)]
    pub price_cents: i64,
    #[field(default = true)]
    pub active: bool,
}
```

Register with `App::new(db).register::<Product>()`. **`allow_anonymous = true` only for intentionally public routes.**

More: [models](docs/models.md) · [database](docs/database.md) · [migrations](docs/migrations.md) · [admin](docs/admin.md).

## Databases

- **SQLite** — bundled rusqlite; file URL relative to cwd.
- **PostgreSQL** — SQLx 0.8.x; set `database.url` in `fexu.toml` or `DATABASE_URL`.

Migrations are shared; backend-specific rebuild rules apply on SQLite. See [database](docs/database.md) and [migrations](docs/migrations.md).

## Authentication and permissions

Argon2id password hashing, staff/superuser flags, role and permission tables, cookie sessions, login CSRF, optional MFA and password reset flows. Admin routes enforce staff and object policies when configured. See [auth](docs/auth.md) and [manual auth & admin](manual/topics/auth-and-admin.md).

## Native admin

Server-rendered Axum + Tera admin for registered models: lists, filters, CRUD, relation pickers, session flash, audit hooks. No separate Node admin bundle. See [admin](docs/admin.md).

**Development preview:** The native admin can opt in to [filters for related records](docs/admin-custom-filters.md#related-records), such as listing articles without a published French translation. This is not included in the published 0.2.0 release.

## Project layout and CLI

Typical generated **fullstack** project: `fexu.toml`, `Cargo.toml`, `apps/*/models`, `migrations/`, `src/`, `templates/`. Commands: `fexu new`, `new app`, `generate model`, `migrate`, `admin`, `dev`, `worker`, `doctor`, `check`, `upgrade`. Reference: [CLI](docs/cli.md) · [manual CLI](manual/reference/cli.md).

## Upgrade from 0.1.2

Already on 0.2.0? See [Preparing to upgrade from 0.2.0 to 0.3.0](manual/how-to/upgrade-0.2-to-0.3.md) for the unreleased source rehearsal.

Published **0.1.2** consumers need explicit source edits; `fexu upgrade` reports drift but does **not** fully rewrite application Rust or databases. Proven paths: published CLI → current checkout on disposable SQLite/PostgreSQL (see acceptance scripts and [upgrade guide](manual/how-to/upgrade-0.1.2-to-0.2.md)). Backup before migrating production data.

## Current status and limits

- **Experimental** — not production-ready; APIs and migrations may change.
- **Published stable release:** `v0.2.0` (all 16 crates). **Next planned milestone:** `v0.3.0`, not yet released. The development workspace uses `0.3.0-dev.1`; the registry generator intentionally pins published 0.2.0. Future version changes must be coordinated across all publishable crates and dependencies.
- See [roadmap](docs/roadmap.md), [capability matrix](docs/django-capability-matrix.md), [release process](docs/crates-io-release.md).
- Do not expose a demo on the public internet without hardening.

## Contributing

- [Contributing](CONTRIBUTING.md) · [first contribution](docs/first-contribution.md) · [good first issues](https://github.com/Iam-Sanja/fexu-rs/labels/good%20first%20issue)
- Report security issues per [SECURITY.md](SECURITY.md), not public issues.

Development checks from the repository root:

```bash
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
```

PostgreSQL tests need `DATABASE_URL` on a **disposable** database. Do not point tests at production or TestShop data.

## License

[MIT](LICENSE-MIT). See [GOVERNANCE.md](GOVERNANCE.md).
The [online manual](https://iam-sanja.github.io/fexu-rs/) follows successful Pages deployments from `main`. If publication is delayed, consult the [manual source](manual/index.md) or the immutable [v0.2.0 manual](https://github.com/Iam-Sanja/fexu-rs/tree/v0.2.0/manual).

Development security maintenance: the mail dependency floor is `lettre 0.11.26`, with `email-encoding 0.4.4` locked, to address RUSTSEC-2026-0665 through RUSTSEC-2026-0669 reported after #352 merged. All 19 checks passed in #353; this is not a new published crate release.

Development dependency maintenance replaces yanked serde, serde_core and serde_derive 1.0.229 with 1.0.230; all 19 checks passed in #354.

The remaining four informational unmaintained dependency warnings and their migration constraints are tracked in the [dependency maintenance assessment](docs/security/unmaintained-dependencies.md). A passing audit is not a production-readiness guarantee.

PR #356 introduced test-only Jiff parity checks. On development source, #358 also uses Jiff 1.1.1 during civil-time resolution; Chrono remains authoritative if results differ or Jiff cannot handle the input. Public date/time types and published 0.2.0 are unchanged.

Development dependency maintenance: Redis client 1.8.4 (optional TLS backend), notify 9.0.0 (CLI watch tooling), and setup-node 7.2.0 (CI only, Node 22 unchanged). These updates do not change published v0.2.0 or public configuration. PR #357 passed all 14 retrieved CI jobs and was merged.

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

PR #381 passed all 14 retrieved CI jobs, including the signed Ubuntu-only PostgreSQL client setup. Superseded #375, #376, #377 and #379 are closed. The next development slice upgrades AES-GCM to 0.11.1, preserving AES-256-GCM, 96-bit random nonces, user UUID associated data, hexadecimal ciphertext/tag and legacy/v2 nonce formats. The existing OS randomness API supplies the nonce and fails closed on entropy failure; malformed nonce lengths are rejected before decryption. An independent fixed ciphertext fixture checks both stored formats and rejection of invalid user/nonce/ciphertext. No key rotation, database migration or MFA reset is intended. PR #382 passed all 14 retrieved CI jobs; #378 is closed as superseded.

PR #382 passed all 14 retrieved CI jobs, including the fixed AES-GCM wire-format fixture and existing MFA tests. Its test-only CodeQL finding #230 was reviewed and resolved; Dependabot #378 is closed as superseded. No production security exception or key rotation is introduced.

Development worker lease sizing rounds fractional handler timeouts up to whole seconds before adding the existing five-second margin. A shared SQLite/PostgreSQL regression verifies that a 1.5-second handler receives a seven-second lease at minimum configuration, sets the stop flag during execution, completes its claimed job and leaves the next job pending with zero attempts. The PostgreSQL check runs inside the existing required database contract. This regression checks cooperative stopping; PR #383 passed all 14 retrieved CI jobs.

PR #383 passed all 14 retrieved CI jobs. Its Linux logs also confirm that the pre-existing SQLite worker subprocess test passed: abrupt termination, lease recovery by a new worker, SIGTERM drain and a pending successor. The next development slice reuses that process contract against an isolated disposable PostgreSQL database and adds an explicit required CI invocation. It verifies a new lease token and owner, the second attempt succeeding and the following job staying pending. The existing SQLite coverage remains. Actual process recovery is Unix-only; Windows continues to exercise cooperative shutdown. PR #384 passed all 14 retrieved CI jobs, including both subprocess recovery tests.

Worker acceptance #87 is closed for the documented v0.3 scope. Final #384 CI passed all 14 jobs; Linux and PostgreSQL logs explicitly confirm both real Unix subprocess recovery tests. Standalone project worker, bounded retries/dead letters, idempotency, transactional enqueue, UTC/fixed/Berlin cron and cross-backend recovery are covered. At-least-once delivery remains; general IANA cron, real Windows signal tests and production deployment gates are not implied.

OIDC development starts with private PKCE S256 verifier primitives (#172): 32 bytes of OS entropy, unpadded base64url, strict RFC 7636 length/alphabet and SHA-256 challenge, redacted Debug, RFC known-answer and invalid-input tests. No authorization transaction, provider HTTP, token validation, account link, session or route is implemented by this slice. RemoteProtocol::is_implemented remains false; #172–#174 stay open. PR #385 passed all 14 CI jobs.

PR #385 passed all 14 CI jobs, including all three PKCE regression tests. The next private OIDC slice adds deployment-pinned issuer, client ID and exact redirect URI validation using the already locked URL parser. Both environments require HTTPS and reject loopback, unspecified addresses, userinfo, fragments, wildcards, whitespace and invalid client IDs; issuer queries are rejected. No development HTTP bypass is introduced. Test-only loopback transport, DNS/SSRF policy, endpoint validation, discovery, state storage and login remain separate work. Configuration Debug and errors redact input. No external login is enabled; PR #386 passed all 14 CI jobs.

PR #386 passed all 14 CI jobs, including the three provider configuration tests. The next private OIDC slice generates independent 256-bit state and nonce values plus a PKCE verifier. Browser values are separated from the pending record, which contains hashes, verifier, exact issuer/client/callback binding, anonymous session ID and a ten-minute expiry. Pure matching rejects wrong session, provider, state, nonce and time boundaries; Debug is redacted. This is not a durable store or atomic consume implementation. No route, network request, login or session issuance is enabled. Database migration, atomic consumption and live anonymous-session checks follow separately. PR #387 passed all 14 CI jobs.

PR #387 passed all 14 CI jobs, including the three authorization material tests. The next development slice adds sealed auth migration 0007_oidc_transactions, preserving migrations 0001–0006 unchanged. The table stores the state hash as primary key, nonce hash, verifier, exact provider binding, anonymous session foreign key with cascading deletion, creation/expiry and expiry index. No raw state or nonce column. This is schema preparation only: insertion, atomic consumption, live session checks, bounded cleanup and network/login integration remain pending. No remote login enabled. PR #388 passed all 14 CI jobs.

PR #388 passed all 14 CI jobs, including the sealed migration planner test and published upgrade contracts. This slice adds private parameter-bound OIDC transaction insertion and atomic DELETE RETURNING consumption on SQLite/PostgreSQL. Both statements require a non-revoked, unexpired anonymous session within the idle window; the caller must still authenticate the cookie and apply CSRF at start. Consumption binds exact provider, state hash, session and expiry; one successful deletion returns the verifier and nonce hash. Database errors are redacted. Tests cover duplicate insert, wrong session, expired/idle/revoked sessions and concurrent callbacks. No route, token request or login enabled; PR #389 passed all 14 CI jobs.

PR #389 passed all 14 CI jobs, including the SQLite and PostgreSQL OIDC transaction store tests. Private expiry maintenance now deletes at most 100 expired transactions per invocation, ordered by expiry and state hash, with an inclusive expiry boundary and bound parameters. Tests exercise invalid limits, exact expiry, repeated bounded batches and preservation of a still-valid callback. This is a callable internal primitive, not a scheduled cleanup or public endpoint. The future authorization start must integrate cookie authentication, CSRF, cleanup and redirect construction; external login remains disabled. PR #390 passed all 14 CI jobs.

PR #390 passed all 14 CI jobs, including bounded expiry cleanup on SQLite and PostgreSQL. The next private authorization start accepts POST only, uses the existing browser cookie/CSRF guard, requires an anonymous actor, constructs eight encoded authorization parameters from deployment-pinned HTTPS configuration, runs bounded expiry cleanup and persists the transaction before returning a redacted redirect value. The pinned authorization endpoint rejects pre-existing query parameters and fragments. No public route, discovery, network request, token exchange or login is enabled; endpoint provenance must remain deployment-owned. PR #391 passed all 14 CI jobs.

PR #391 passed all 14 CI jobs, including both authorization start regressions. Private callback preflight accepts GET with a bounded visible-ASCII code and generated-format state, rejects provider errors or missing parameters, authenticates the existing anonymous cookie without creating a new session, and consumes state atomically before producing redacted exchange input. A user session is not downgraded. The shared start/callback contract now runs on SQLite and PostgreSQL, including foreign cookies, invalid callbacks and concurrent replay. HTTP query parsing must reject duplicates before invoking this boundary; discovery, token transport, identity validation and login remain disabled. PR #392 passed all 14 CI jobs.

PR #392 passed all 14 CI jobs, including the shared SQLite/PostgreSQL start/callback contract. The private raw-query boundary now caps input at 16 KiB and 32 parameters, strictly decodes form percent escapes and UTF-8 once, rejects decoded duplicate names and control characters, and checks optional issuer against the exact configured issuer before consuming state. Unknown unique extension parameters are ignored. Both database contracts exercise duplicate and wrong-issuer rejection before concurrent valid callbacks. The CI workflow now runs a fast Rustfmt preflight before expensive jobs; existing checks are retained. Public routes, discovery, network transport and login remain disabled. PR #393 passed all 15 jobs (12 CI jobs and three additional workflows), including the Clippy correction and pinned MinIO pull retry.

The next private OIDC slice constructs a redacted public-client authorization-code token request from consumed callback input and a deployment-pinned HTTPS token endpoint. The form binds the stored exact redirect URI, client ID, code and S256 verifier; configuration mismatch fails closed. No confidential-client authentication, HTTP transport, discovery, token validation or session issuance is enabled. PR #394 passed all 15 jobs.

The next private OIDC slice adds bounded token-response parsing: require HTTP 200 and a JSON object with a nonempty ID token, access token and Bearer token type; reject duplicate recognized fields, provider errors, malformed or oversized responses. Access and refresh tokens are not retained. The ID token remains unverified and redacted; no HTTP transport, discovery, signature validation or login is enabled. PR #395 passed all 15 jobs.

The next private OIDC slice adds a conservative IP-address admission policy for future provider transport. It rejects private, loopback, link-local, multicast, documentation, shared, reserved and IPv4-embedded IPv6 addresses, and requires every address in a nonempty DNS answer to pass. No DNS resolution, socket connection, redirect handling or HTTP transport is implemented; the future transport must pin the checked addresses to the actual connection. No login is enabled. PR #396 passed all 15 jobs.

The next private OIDC slice binds a deployment-owned HTTPS endpoint to a bounded, validated socket-address list. It preserves the original DNS host for TLS identity verification, enforces the configured port, rejects mixed unsafe answers and mismatched IP literals, and deduplicates addresses. No DNS lookup, socket connection, HTTP client or login is implemented. Future transport must use only these checked socket addresses without resolving again, while verifying TLS against the original endpoint. PR #397 passed all 15 jobs.

The next private OIDC slice resolves deployment-owned HTTPS endpoints through a single bounded resolver call, with a five-second timeout and a maximum of 32 returned addresses. IP literals bypass DNS but still pass the address policy. Resolver failure, timeout, empty or mixed unsafe answers fail closed with redacted errors. Deterministic injected-resolver tests require no external provider. The resulting plan preserves the endpoint and configured port. No TCP, TLS or HTTP connection or login is implemented; the future connector must use the checked addresses without re-resolution. PR #398 passed all 15 jobs.

The next private OIDC slice adds direct TCP connection establishment using only the validated socket addresses, with one five-second deadline for all attempts and redacted failures. The connected peer must match the selected socket address. The original endpoint remains attached for future TLS identity verification. Deterministic connector tests exercise fallback, timeout and peer mismatch without external networking. No TLS handshake, HTTP request, token transmission or login is enabled. PR #399 passed all 15 jobs.

The next private OIDC slice adds a TLS handshake over the validated TCP connection using the existing locked rustls, tokio-rustls and webpki-roots packages. It verifies the original DNS name or IP identity against public trust roots, uses an explicit ring provider and TLS 1.2/1.3, and bounds the handshake to five seconds. No certificate bypass, custom production trust root, HTTP request or login is enabled. Identity construction and timeout regressions require no external network; full local certificate-chain acceptance remains a follow-up. PR #400 passed all 15 jobs, including the scoped ring provider deprecation exception.

The next private OIDC slice adds in-memory TLS client/server certificate-chain regressions with a dedicated test-only CA and leaf key. The same client configuration builder as production must accept the trusted matching DNS identity and reject a wrong name and an untrusted chain. Production still uses only public WebPKI roots and retains the scoped ring deprecation exception; no test root is exposed through production configuration. HTTP transport and external login remain disabled. PR #401 passed all 15 jobs.

The next private OIDC slice adds a single HTTP/1.1 token POST over the checked DNS/TCP/TLS path using Hyper. The endpoint supplies the exact request path and Host authority, the form body is sent once, redirects are not followed, and only HTTP 200 JSON responses are admitted. A ten-second HTTP deadline, bounded header buffer and 64 KiB streamed response limit protect the exchange; connection tasks are aborted on completion or cancellation. The result retains the pending authorization and an unverified ID token only. In-memory HTTP regressions exercise request framing, redirect refusal and response limits; full composed mock-provider acceptance remains pending. No public login is enabled. PR #402 passed all 15 jobs after retrying Docker Hub infrastructure failures.

The next private OIDC slice adds composed in-memory TLS and HTTP token transport regressions using the existing synthetic certificate fixtures. A trusted matching endpoint must receive the exact form POST and return an unverified ID token; wrong DNS identity and an untrusted CA must fail before HTTP application data is sent. The same bounded TLS handshake and HTTP exchange helpers are used in production and tests. No production trust bypass, new dependencies or external network access is introduced. Full DNS/TCP-to-token mock-provider acceptance and identity validation remain pending. PR #403 passed all 15 jobs.

The next private OIDC slice adds strict compact JWS framing and protected-header admission before trusted key selection. It requires exactly three canonical unpadded base64url segments, a bounded JSON object header, a nonempty bounded kid and an asymmetric algorithm from the supplied allowlist. Duplicate or unsupported header fields, including embedded keys and remote key URLs, are rejected. The original signing input is preserved byte-for-byte; claims remain opaque until signature verification. No JWKS retrieval, signature verification, claims acceptance or login is enabled. PR #404 passed all four workflows.

The next private OIDC slice adds bounded JWKS document admission and exact kid/algorithm selection. It supports RSA RS256 and P-256 ES256 public verification keys, rejects ambiguous duplicate key IDs and malformed selected key material, and respects signing use and verify-only key operations. Unsupported key types are not selected. The document must come from the trusted provider path; retrieval, cache/refresh, cryptographic signature verification and login remain pending. PR #406 passed all 15 jobs.

The next private OIDC slice verifies RS256 and ES256 signatures using the existing locked ring implementation and the exact original JWS signing input. Key selection is performed against the supplied trusted JWKS, RSA uses PKCS#1 v1.5 SHA-256 and ES256 uses fixed-width JOSE signatures and uncompressed P-256 public points. Only successful verification yields a separate signature-verified payload type; identity claims are not yet validated. Tests exercise real signatures, tampering and wrong keys. JWKS retrieval, rotation, claims validation and login remain pending. PR #407 passed all 15 jobs.

The next private OIDC slice validates signature-verified claims against the consumed authorization transaction: exact issuer, client audience and authorized party, required integer expiry and issued-at timestamps, optional not-before, a fixed maximum 60-second skew, hashed nonce and nonempty bounded ASCII subject. It rejects duplicate recognized claims and ambiguous audience arrays. A separate redacted identity type retains only issuer, subject, expiry and optional JWT ID for subsequent replay enforcement. No account lookup, replay cache, JWKS retrieval or session issuance is enabled. PR #408 passed all 15 jobs.

The next private OIDC slice adds JWKS retrieval from an explicitly deployment-pinned HTTPS endpoint using the existing checked DNS, pinned TCP, verified TLS and bounded HTTP/1.1 response path. A credential-free GET accepts HTTP 200 application/json or application/jwk-set+json only; redirects are not followed. The same 10-second HTTP deadline, 32 KiB header buffer and 64 KiB streamed body limit apply. The result is parsed by the existing bounded JWKS admission layer. Discovery, cache lifetime, one-refresh rotation, full mock integration and login remain pending. PR #409 passed all 15 jobs.

The next private OIDC slice adds an endpoint-bound, single-document in-process JWKS cache with a five-minute monotonic lifetime and a 30-second minimum interval between fetch attempts. A missing kid may trigger one refresh when the cooldown permits; known but incompatible keys or invalid signatures never trigger refresh. Expired documents are not used, refresh failure clears the cached document, and successful replacement does not merge retired keys. The cache is mutable and requires caller serialization; shared service wiring, discovery, replay enforcement and login remain pending. PR #410 passed all 15 jobs.

The next private OIDC slice adds bounded provider discovery metadata admission. The issuer must exactly match deployment configuration. Authorization, token and JWKS URLs must pass the existing HTTPS endpoint checks and share the issuer origin. Explicit authorization-code, S256 PKCE and public-client support are required; the advertised signing algorithms are intersected with RS256 and ES256. Unknown extension fields are ignored and duplicate recognized fields fail closed. Discovery retrieval and runtime provider wiring remain pending; no public login is enabled. PR #411 passed all 15 jobs.

The next private OIDC slice retrieves discovery metadata from the configured issuer's appended /.well-known/openid-configuration path, preserving tenant paths and removing one trailing slash. The credential-free GET uses checked DNS, pinned TCP, verified TLS and the existing bounded HTTP reader; only HTTP 200 application/json is accepted, without redirects. The returned document must pass exact issuer and restricted endpoint admission before use. In-memory HTTP regressions cover request framing, wrong issuer and response rejection. Shared runtime provider wiring, replay enforcement and login remain pending. PR #412 passed all 15 jobs.

The next private OIDC slice composes deployment-owned configuration, verified discovery, authorization start, atomic callback consumption, token exchange, the discovered algorithm allowlist, serialized endpoint-bound JWKS cache and claims validation in one internal provider. The provider owns its configuration and retains a single cache across callbacks; cache lock acquisition and the whole callback have bounded deadlines. The final claims check uses the current time after network verification. The result is not a login or session and retains the original anonymous session binding for future acceptance. Replay enforcement, account linking, confidential clients, full mock integration and public routes remain pending. PR #413 passed all 15 jobs.

The next private OIDC slice adds integrated signed-token regression tests through the composed provider validation path. Test-only cache seeding supplies an in-memory JWKS without changing production endpoint or TLS policy. Real ES256 signatures exercise successful claims and anonymous-session binding, wrong issuer and audience, missing or wrong nonce, expiry, tampering, and wrong signing keys. No external provider is contacted. These tests begin after token exchange; full mock HTTP, rotation integration, replay enforcement, account linking and browser acceptance remain pending. PR #414 passed all 15 jobs.

The next private OIDC slice adds sealed auth migration 0008_oidc_links, preserving migrations 0001–0007 unchanged. The table stores a local user foreign key, exact issuer and subject, link ID and creation time, with a unique issuer/subject pair and user lookup index. No email, provider privileges or tokens are stored. This is schema preparation only: explicit reauthenticated linking, active-user resolution, unlink and transactional account-close cleanup remain pending. No remote login is enabled. PR #415 passed all 15 jobs.

The next private OIDC slice adds read-only account-link resolution from validated claims. A parameter-bound join uses the exact issuer/subject pair and requires an active local user; missing, foreign, case-mismatched or disabled identities fail closed. Only the local UUID is returned, never password hashes or provider privileges. No email lookup, automatic link creation or session issuance occurs. SQLite and disposable PostgreSQL regressions cover identity isolation, duplicate link rejection and disabled accounts. Reauthenticated linking, unlink, transactional close cleanup and final session acceptance remain pending. PR #416 passed all 15 jobs.

The next private OIDC slice deletes all external identity links for the closing local account inside the existing account-close transaction, alongside deactivation, session revocation and MFA cleanup. The local user row remains and other users' links are untouched. Failed password reauthentication leaves links unchanged. The shared SQLite/PostgreSQL link-store regression checks these boundaries and verifies that reactivating the local row cannot resurrect a removed link. Explicit authenticated linking, unlink, replay enforcement and session acceptance remain pending; no remote login is enabled. PR #417 passed all 15 jobs.

The next private OIDC slice introduces separate authenticated linking transaction material with explicit confirmation and fresh local password/second-factor reauthentication. It binds the pending authorization to both local user and session, checks exact provider configuration and expiry, and keeps login and linking material distinct. No link is written, no route is enabled and no durable linking transaction is yet stored. Atomic persistence and callback consumption, confirmation binding at final acceptance, unlink and login remain pending. PR #418 passed all 15 jobs.

The next private OIDC slice adds sealed auth migration 0009_oidc_link_transactions, preserving migrations 0001–0008 unchanged. The separate table stores hashed state and nonce, PKCE verifier, exact provider configuration, creation and expiry, and foreign keys to both the local user and authenticated session, with expiry/session/user indexes. The existing anonymous transaction table remains separate. Live ownership checks, atomic insertion and consumption, expiry cleanup and final confirmation remain pending. The schema alone does not establish that the session belongs to the user. No account link or remote login is enabled. PR #419 passed all 15 jobs.

The next private OIDC slice persists authenticated linking material and atomically consumes it with DELETE RETURNING. Both operations require an active local user and a live authenticated session owned by that user, with expiry and idle bounds. State, user, session and exact provider configuration bind consumption. A bounded cleanup removes expired transactions. Shared SQLite and disposable PostgreSQL tests cover replay, concurrent consumption, wrong session/provider, disabled users and cleanup. No route, token exchange for linking, final confirmation or link write is enabled. Final acceptance must independently recheck the actor. PR #420 passed all 15 jobs.

The next private OIDC slice adds an authenticated browser start and callback preflight. Start requires POST, a live user cookie, existing CSRF validation, local password/second-factor reauthentication and explicit confirmation. Callback requires GET, strict query parsing and the same live user/session and provider configuration; successful consumption produces a distinct, redacted, unverified linking exchange input. Anonymous login state cannot enter the linking path and vice versa. The existing shared SQLite/PostgreSQL authorization contract now covers missing CSRF, anonymous and foreign cookies, wrong session, malformed/provider-error responses, cross-flow state isolation and concurrent/replayed callbacks. No linking token exchange, final confirmation, account-link write, public route or session issuance is enabled. PR #421 passed all 15 jobs.

The next private OIDC slice completes the authenticated linking token exchange and claims candidate. The typed token request and exchange retain the distinct pending-link context; the existing pinned HTTPS transport, PKCE form encoding, provider algorithm allowlist, trusted JWKS cache, signature and claims validation are shared with login. A redacted linking candidate carries the validated issuer/subject claims, original local user/session and transaction expiry. The browser actor and transaction expiry are rechecked after the exchange; final acceptance must still recheck them inside the link-write boundary. Local signed-token composition tests cover successful binding, encoded codes and PKCE, wrong issuer/audience/nonce, expired or invalid claims, forged tokens, replay and logout during exchange, with no external provider. No link write, unlink, final confirmation, public route or session issuance is enabled. PR #422 passed all 15 jobs.

The next private OIDC slice adds explicit server-owned linking candidate confirmation and atomic link insertion. Confirmation consumes the candidate and a valid single-use local reauthentication proof, requires POST, existing CSRF validation, affirmative confirmation, the exact live user/session and unexpired claims/transaction. The write transaction locks the active user and owned non-revoked session in account-close order, rechecks expiry/idle bounds and refuses issuer/subject conflicts without reassignment. Only link metadata is inserted; email, privileges, roles and session issuance stay unchanged. Shared SQLite/disposable PostgreSQL tests exercise confirmation, proof replay, identity collision, different issuers, concurrent inserts, stale ownership, expiry, logout and account-close cleanup. The candidate is server-owned in memory: durable handoff across HTTP requests, public routes, unlink, remote login/MFA and complete browser/mock acceptance remain pending. PR #423 passed all 15 jobs.

The next private OIDC slice adds durable, server-owned linking candidate handoff via additive migration `0010_oidc_link_candidates`. The callback stages only verified issuer/subject, exact deployment binding, owning user/session and timestamps; the browser handle is independently random and only its digest is stored. The candidate expires within five minutes and never outlives the original verified claims or transaction. Confirmation requires POST, CSRF, explicit approval and matching live session/provider, atomically consumes the record once, and delegates to the existing single-use local reauthentication and atomic link write. Expired candidates are purged in bounded batches. No provider tokens, passwords or reauthentication proofs are persisted in the candidate table. Shared SQLite/disposable PostgreSQL coverage includes restart, ownership, expiry, provider mismatch, replay and concurrent consumption. Public routes, identity preview, unlink, remote login/MFA and complete browser/mock acceptance remain pending. PR #424 passed all 15 jobs.

The next private OIDC slice adds a read-only verified identity preview and explicit cancellation of a staged link. Both require POST, existing CSRF validation, the live owning user/session, exact issuer/client/callback configuration, the opaque handle and an unexpired candidate. Preview and atomic consumption share one database authorization predicate; preview returns only issuer, subject and expiry with redacted Debug and does not create links, extend expiry or consume the handle. Cancellation atomically consumes the record without a reauthentication proof or link mutation; confirmation and cancellation compete for the same record. Shared SQLite/disposable PostgreSQL tests cover repeat previews, rejected methods, missing CSRF, foreign sessions, mismatched provider, expiry, logout, cancellation/replay and confirmation races. Future HTTP integration must render identity strings only as escaped text, keep handles out of URLs/logs and use no-store responses; public routes, unlink, remote login/MFA and complete browser/mock acceptance remain pending. PR #425 passed all 15 jobs.

The next private OIDC slice adds explicit unlink for one owned link ID. POST, existing CSRF validation, affirmative confirmation and a single-use local reauthentication proof bind the operation to the live user/session; the proof deadline and session liveness are checked again under the same ordered user/session locks as link insertion and account close. Deletion is restricted to that user's selected link. An absent or structurally invalid password hash cannot justify deleting the last remaining external identity, and concurrent deletions serialize on the user row. The operation never deletes the user, changes their email or privileges, revokes unrelated sessions or alters other links. Shared SQLite/disposable PostgreSQL tests cover foreign ownership, proof replay, cancellation, last-link protection with missing password, concurrent deletion, expiry and logout. Passwordless accounts are not enabled. Public listing/unlink routes, safe HTML rendering, remote login/MFA and complete browser/mock acceptance remain pending. PR #426 passed CI, security and documentation checks and is merged into main.

The next private OIDC slice adds a bounded owner-only identity listing for authenticated GET requests. The query checks active user and live session ownership in the same statement as the projection, distinguishes an empty page from an invalid session, and returns at most 100 link IDs, issuers and subjects using an exclusive UUID cursor. No tokens or credentials are returned. Shared SQLite/PostgreSQL contract tests cover ownership, cursor traversal, empty pages, missing cookies, rejected methods and logout. Public routes, escaped rendering, remote login/MFA and complete browser/mock acceptance remain pending. PR #428 passed CI and is merged.

OIDC management HTTP slice (unreleased, PR #429 merged after successful CI): `GET /auth/oidc/links` accepts an optional exclusive UUID `after` cursor and returns JSON `links` (id, issuer, subject) and `next`. `POST /auth/oidc/unlink` accepts JSON `link_id`, `proof`, `confirmed` and the existing CSRF header; success is HTTP 204. Both require a local browser session and return no-store responses from the handlers. Unlink retains single-use reauthentication, ownership and last-login protection. Remote login, HTML rendering and complete mock/browser acceptance remain pending.

HTTP regression coverage (PR #430 merged after successful CI): shared SQLite/PostgreSQL tests check separate owner and foreign-account listing responses and reject malformed UUID pagination cursors with HTTP 400.
