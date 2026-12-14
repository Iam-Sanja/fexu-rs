# Documentation versions

| Version | Status | Documentation |
| --- | --- | --- |
| **0.2.0** | **Published** on GitHub and crates.io (all 16 crates) | Published release snapshot; see the [release](https://github.com/Iam-Sanja/fexu-rs/releases/tag/v0.2.0) |
| **0.1.2** | Previous published release | [Upgrade to 0.2.0](how-to/upgrade-0.1.2-to-0.2.md) |
| **0.3.0** | **In development** (`0.3.0-dev.1` source only), not released | [Development roadmap](https://github.com/Iam-Sanja/fexu-rs/blob/main/docs/roadmap.md); [upgrade rehearsal](how-to/upgrade-0.2-to-0.3.md), no registry installation yet |

## Install the latest published release

```sh
cargo install fexu-cli --version 0.2.0 --locked
cargo add fexu@0.2.0
```

The published 0.2.0 CLI generates projects with `fexu = "=0.2.0"` (plus `admin-ui` for fullstack). For unreleased development work, install a CLI from a matching repository checkout and generate with `--fexu-path`.

## Versioning policy

GitHub source and crates.io are different distribution channels. The README's dynamic crates.io badges show **published** registry versions, not unreleased code. All 16 workspace crates and internal dependencies use the unpublished `0.3.0-dev.1` source version. Registry scaffolding and published installation instructions remain on `0.2.0`. Never imply that a development version is already published.

The online manual follows the latest `main` when its GitHub Pages deployment succeeds; it is **not** a frozen documentation snapshot of a release tag. To consult an immutable 0.2.0 source snapshot, use [the tagged manual](https://github.com/Iam-Sanja/fexu-rs/tree/v0.2.0/manual).

If a Pages deployment is delayed or fails, the online manual may lag behind the repository. Consult the [current manual source](https://github.com/Iam-Sanja/fexu-rs/tree/main/manual) and the [publication workflow status](https://github.com/Iam-Sanja/fexu-rs/actions/workflows/docs-pages-preview.yml). The published crate version and release snapshot are unaffected.

Development dependency maintenance replaces the yanked Serde family 1.0.229 with 1.0.230. All 19 checks passed in #354. This does not change the published 0.2.0 release or installation instructions.

The development dependency audit at #354 passed with four informational unmaintained warnings concerning Chrono, Chrono-TZ, Chrono-TZ-Build and Humantime. Their removal requires coordinated compatibility work, not a routine patch update. See the [engineering assessment](https://github.com/Iam-Sanja/fexu-rs/blob/main/docs/security/unmaintained-dependencies.md). Published versions and supported installation commands are unchanged.

Development source uses Jiff 1.1.1 for a guarded civil-time comparison at runtime. Chrono remains authoritative on differences and unsupported inputs. This does not change public date/time types or published installation instructions.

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

PR #387 passed all 14 CI jobs, including the three authorization material tests. The next development slice adds sealed auth migration 0007_oidc_transactions, preserving migrations 0001–0006 unchanged. The table stores the state hash as primary key, nonce hash, verifier, exact provider binding, anonymous session foreign key with cascading deletion, creation/expiry and expiry index. No raw state or nonce column. This is schema preparation only: insertion, atomic consumption, live session checks, bounded cleanup and network/login integration remain pending. No remote login enabled. CI pending.
