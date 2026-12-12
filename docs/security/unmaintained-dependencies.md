# Unmaintained dependency assessment

Reviewed 2026-12-10 against main `6026f7e`. Evidence: [PR #354](https://github.com/Iam-Sanja/fexu-rs/pull/354), [Cargo audit job](https://github.com/Iam-Sanja/fexu-rs/pull/354/checks), workspace manifests, Cargo.lock, and official RustSec advisory database. The audit on #354 passed with four informational warnings; this is not a claim that the dependency graph has no future security risk.

## Current dependency paths

| Crate | Locked version | Advisory | Enabled dependency paths (lockfile) |
| --- | --- | --- | --- |
| chrono | 0.4.45 | [RUSTSEC-2026-0543](https://rustsec.org/advisories/RUSTSEC-2026-0543.html) | Fexu public/core/admin/forms/jobs/db/migrations, SeaQuery, SQLx, Tera, object_store |
| chrono-tz | 0.9.0 | [RUSTSEC-2026-0555](https://rustsec.org/advisories/RUSTSEC-2026-0555.html) | fexu-core and Tera 1.20.1 |
| chrono-tz-build | 0.3.0 | [RUSTSEC-2026-0559](https://rustsec.org/advisories/RUSTSEC-2026-0559.html) | chrono-tz 0.9.0 |
| humantime | 2.4.0 | [RUSTSEC-2026-0542](https://rustsec.org/advisories/RUSTSEC-2026-0542.html) | optional S3 backend via object_store 0.14.2 |

All four RustSec records classify the issue as unmaintained and list no patched releases. Chrono's advisory recommends Jiff or time. The official registry index still lists Chrono 0.4.45 and Humantime 2.4.0 as their latest releases at review. Chrono-TZ 0.10.4 exists but is also affected; it cannot satisfy Tera 1.20.1's ^0.9 requirement. Its build dependency is optional under its default configuration, but changing only Fexu's direct version would leave the old Tera dependency path. Tera 2.4.0 registry metadata no longer lists Chrono or Chrono-TZ; it is a major-version migration, not a validated drop-in replacement. object_store 0.14.2 still requires Chrono and Humantime.

## Migration order and acceptance

1. Evaluate Jiff for civil-time interpretation in `crates/fexu-core/src/civil.rs`, preserving the existing public Chrono boundary initially. Validate IANA names, UTC, ambiguous folds, gaps, invalid zones, canonical serialization, precision and form/filter/display parity. Do not claim removal while transitive dependencies remain.
2. Evaluate Tera 2 independently across admin and mail templates. Preserve escaping, filters, date behavior, template inheritance and rendered output; run browser and mail regressions. Confirm actual resolved features and MSRV before adopting.
3. Plan the public temporal migration. `crates/fexu/src/lib.rs` reexports Chrono and its prelude types, generated timestamps use Chrono, and core traits and clock helpers expose it. Coordinate changes in model derives, SQLite/PostgreSQL value conversions, SeaQuery, SQLx, migrations, jobs and application examples. Require an explicit compatibility/upgrade policy and maintainer review before breaking public types.
4. Track upstream object_store support for maintained time/duration dependencies. Do not drop S3 support or replace its conditional-write, TLS and recovery contracts just to silence an informational warning. Require optional-feature locked builds, TLS MinIO and recovery regressions for any replacement.
5. Verify the complete locked graph on all targets and optional features. Preserve MSRV 1.89, cross-platform CI, PostgreSQL, SQLite, browser, published-version upgrade, security and documentation checks. Re-run cargo audit and record actual remaining warnings; no ignores or weakened audit gates.

## Scope and policy

This assessment changes documentation only; it does not migrate any dependency or close a release acceptance criterion. Keep tracking in [#92](https://github.com/Iam-Sanja/fexu-rs/issues/92), [#93](https://github.com/Iam-Sanja/fexu-rs/issues/93) and [#94](https://github.com/Iam-Sanja/fexu-rs/issues/94). Reassess upstream releases before each implementation PR. The published v0.2.0 snapshot stays immutable. No release or production-readiness declaration follows from this assessment.

## First executable evaluation

After #355 passed all 19 checks, the first migration slice adds Jiff 1.1.1 only as a core dev-dependency, with bundled timezone data and system discovery disabled. The parity matrix compares existing civil conversion results and stable validation codes across seven representative zone/date combinations and all three fold choices. This is not a full timezone database equivalence proof; historical rules, supported ranges, input syntax and formatting still need review before production migration. PR #356 passed its parity test and all 14 retrieved CI jobs; no runtime change or warning removal is claimed.

PR #335 was closed without merging: upgrading direct chrono-tz would retain the old Tera dependency and add a second unmaintained version. Continue with Jiff instead.

The next civil-time migration slice promotes Jiff 1.1.1 to a core runtime dependency and compares its result with the existing Chrono resolver before returning it. Chrono remains authoritative on differences, unsupported dates, leap seconds and zone lookup failures. The public Copy zone type, exact IANA names, input syntax and formatting remain unchanged. The parity matrix adds a pre-epoch fractional timestamp (24 cases total). This guarded transition passed all four workflows in #358; Chrono-TZ remains in the graph.

The reverse civil-time migration evaluation checks nine fixed UTC-to-local examples against both Jiff and the existing display path, including both sides of Berlin and Lord Howe overlaps, a spring transition, the Apia date skip, a quarter-hour offset and pre-epoch nanoseconds. It also checks local-to-UTC round trips with explicit folds. The matrix passed all 14 retrieved CI jobs in #368 before the guarded formatter change.

PR #368 passed all 14 retrieved CI jobs and verified nine reverse conversion fixtures. The next slice adds guarded Jiff runtime display for configured IANA zones, checking canonical local text and fold against Chrono and retaining the legacy result on divergence or unsupported input. UTC and public types are unchanged. The reverse matrix now exercises the actual Jiff display helper independently; an additional leap-second display fallback regression is included. PR #369 passed all 14 retrieved CI jobs; Chrono-TZ removal is not claimed.

PR #369 passed all 14 retrieved CI jobs and merged guarded runtime display. Before removing the direct chrono-tz dependency, the next acceptance slice inventories every legacy zone name and compares six historical/current/future UTC samples per non-UTC zone, with all three local fold choices. Missing Jiff names and display differences are reported, not silently treated as equivalence; public guarded outcomes must still match Chrono. Separate tests preserve exact names, aliases, Copy semantics and legacy dates outside the Jiff range. This is sampled evidence, not exhaustive transition equivalence. No dependency removal or behavior change; #370 passed all 14 retrieved CI jobs.

PR #370 passed all 14 retrieved CI jobs, including the legacy-zone inventory and range boundaries. Its successful test output was captured by the Rust harness, so the actual differences were not visible. The next acceptance slice explicitly runs the locked inventory with --nocapture in the existing Linux CI job and reports missing zone names, direct Jiff display differences and direct Jiff parsing differences (including fold choice) separately. Guarded public outcomes still must match Chrono. These are bounded samples, not exhaustive equivalence. The report must be reviewed before selecting a replacement policy; no runtime or dependency change is included.

PR #371 passed all 14 retrieved CI jobs after retrying a registry failure. Its Linux inventory compared 3,564 displays and 10,692 parse cases over 594 non-UTC legacy zone names: zero missing names, 21 display and 21 parsing differences (the same zone/time pairs, all parsing differences with no fold). Chrono remains authoritative. See the dependency assessment for the recorded evidence and migration decision.

The PostgreSQL 17/18 fixture job now explicitly downloads each image with up to three attempts (90 seconds per attempt; 5 and 10 second delays), then starts the container with --pull=never. Exhausted pulls fail the job; container startup, readiness and actual tests are not retried. Mock regression coverage checks first-attempt success, recovery after one/two failures and final failure. Other GitHub-managed service image pulls are unchanged. PR #372 passed all 14 retrieved CI jobs.

## Observed compatibility differences (2026-12-11)

Source: [Linux CI job for #371](https://github.com/Iam-Sanja/fexu-rs/actions/runs/48864333901/job/150263398061). All guarded public results still matched the legacy oracle. The differing UTC sample pairs were:

| UTC sample | Zone names |
| --- | --- |
| 1900-01-15 12:00 | Africa/Blantyre, Africa/Bujumbura, Africa/Gaborone, Africa/Harare, Africa/Kigali, Africa/Lubumbashi, Africa/Lusaka, Africa/Maputo, Asia/Choibalsan, CET, EET, EST, HST, MET, WET |
| 1970-01-15 12:00 | WET |
| 2000-07-15 12:00 | Asia/Choibalsan |
| 2026-07-15 12:00 | America/Asuncion |
| 2050-07-15 12:00 | Africa/Casablanca, Africa/El_Aaiun, America/Asuncion |

Do not infer which database is correct merely from disagreement. Do not silently substitute UTC for unsupported zoned instants, change the public Copy/static-label contract or drop leap-second behavior. Before removing chrono-tz, explicitly review a versioned TZDB behavior policy, historical aliases and the supported civil range; verify actual old/new offsets and round trips. Do not hard-code exceptions based only on six sampled dates. No advisory removal is claimed.

## Proposed timezone migration contract

- Preserve persisted UTC instants and database representations. Never rewrite stored timestamps to reconcile different timezone rules.
- Keep the existing default UTC path and exact legacy zone labels, aliases, Copy semantics and public Chrono types. Treat additions to accepted names as explicit compatibility changes.
- A future Jiff-only zoned API must reject unsupported civil inputs explicitly, including out-of-range values and leap seconds, rather than silently normalizing or returning UTC. The existing infallible display API cannot adopt that error contract without a compatibility decision.
- For v0.3.0 retain legacy-authoritative behavior unless a reviewed migration explicitly adopts the bundled Jiff rules and documents changed local-time interpretation. Do not select rules by a handful of sampled dates. Do not promise that future civil schedules retain the same UTC instant after a timezone database update.
- Before a cutover, inspect the actual old/new civil values and resolved instants, verify Jiff self-round-trips for divergent display samples, document the affected behavior in the upgrade guide, and decide how to expose unsupported display inputs. A clean audit alone is not sufficient.

This slice extends the existing CI report with both engines' actual values and asserts Jiff's own round-trip on divergent display samples when Jiff produces a value. It does not change runtime behavior. PR #373 passed all 14 retrieved CI jobs.

PR #373 passed all 14 retrieved CI jobs. All 21 divergent Jiff display samples round-tripped under Jiff's own rules. Actual examples: America/Asuncion at 2026-07-15 12:00 UTC displays 08:00 with legacy rules and 09:00 with Jiff; Africa/Casablanca at 2050-07-15 12:00 UTC displays 13:00 versus 12:00. Legacy behavior remains authoritative. Further dependency cutover requires an explicit reviewed compatibility policy; prioritize remaining functional v0.3.0 acceptance work meanwhile.
