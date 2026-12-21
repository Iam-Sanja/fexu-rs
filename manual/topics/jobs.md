# Background jobs

Fexu includes persistent background job infrastructure with a worker runner and job inspection CLI.

Generate a worker:

```sh
fexu generate worker
```

For the development version, you can [check recent polling](../how-to/deployment.md#check-worker-polling) for each worker pool with `fexu check --deploy`. Keep the heartbeat directory separate from uploads and static files.

Run the worker process separately from the web server:

```sh
fexu worker --concurrency 2 --poll-ms 1000
```

Inspect and operate jobs:

```sh
fexu jobs list
fexu jobs failed
fexu jobs inspect JOB_ID
fexu jobs retry JOB_ID --yes
fexu jobs cancel JOB_ID --yes
```

Delivery is at least once, not exactly once. Crashed attempts consume the configured retry budget; a worker discovering an expired final attempt marks it failed rather than executing another attempt. Inspect the previous external effect before explicitly retrying. Ctrl+C (Windows/Linux) and SIGTERM (Unix) stop new claim batches while already-started claims and handlers finish or time out. PostgreSQL supports up to four concurrent handler futures per worker; SQLite remains serial.

`fexu worker` runs the built-in supported worker behavior. To process application-specific job handlers, generate and configure a dedicated worker process with those handler registrations. A job's payload may contain sensitive business data, so `jobs inspect --show-payload` should be used only when authorized. See [CLI reference](../reference/cli.md).

Development cron search now checks calendar fields before resolving timezone offsets and resolves the earlier Berlin fold without allocating a candidate vector. The UTC result is checked against the supported timestamp range. The existing five-field grammar, UTC/fixed/Berlin zone set, 366-day search limit, gap skipping, earlier-fold rule and at-least-once delivery remain unchanged. New regression tests cover sparse/impossible schedules, overlap boundaries and a fixed-offset UTC range boundary. PR #374 passed all 14 retrieved CI jobs.

Development worker registry captures the validated handler timeout once at registration and reuses it for lease sizing and execution. A stateful handler can no longer change its timeout after validation or between claim and execution. A regression test uses a handler that would otherwise return 900 seconds after its initial valid timeout. Existing timeout limits, delivery semantics and public signatures are unchanged. PR #380 passed all 14 retrieved CI jobs.

Development worker lease sizing rounds fractional handler timeouts up to whole seconds before adding the existing five-second margin. A shared SQLite/PostgreSQL regression verifies that a 1.5-second handler receives a seven-second lease at minimum configuration, sets the stop flag during execution, completes its claimed job and leaves the next job pending with zero attempts. The PostgreSQL check runs inside the existing required database contract. This regression checks cooperative stopping; PR #383 passed all 14 retrieved CI jobs.

PR #383 passed all 14 retrieved CI jobs. Its Linux logs also confirm that the pre-existing SQLite worker subprocess test passed: abrupt termination, lease recovery by a new worker, SIGTERM drain and a pending successor. The next development slice reuses that process contract against an isolated disposable PostgreSQL database and adds an explicit required CI invocation. It verifies a new lease token and owner, the second attempt succeeding and the following job staying pending. The existing SQLite coverage remains. Actual process recovery is Unix-only; Windows continues to exercise cooperative shutdown. PR #384 passed all 14 retrieved CI jobs, including both subprocess recovery tests.

Worker acceptance #87 is closed for the documented v0.3 scope. Final #384 CI passed all 14 jobs; Linux and PostgreSQL logs explicitly confirm both real Unix subprocess recovery tests. Standalone project worker, bounded retries/dead letters, idempotency, transactional enqueue, UTC/fixed/Berlin cron and cross-backend recovery are covered. At-least-once delivery remains; general IANA cron, real Windows signal tests and production deployment gates are not implied.
