# Worker

[Overview](index.md) · Jobs: [jobs.md](jobs.md) · Security: [job-security.md](job-security.md)

**Implemented.** Milestone v0.27.1. `fexu worker` does not start a web server and only runs the mail handler. `fexu dev` does not start a worker. An installed app does not perform jobs through `App::install`. Application handlers start via `WorkerHost` in the project binary.

## Public launch API

```rust
let project = fexu::migrations::discover_project(&root)?;
let mut host = fexu::jobs::WorkerHost::from_project(&project)?
    .with_mail(fexu::mail_for(&project));
NotesApp.register_jobs(host.registry_mut())?;
host.run_until_ctrl_c()?;
```

`WorkerHost::new` accepts a `WorkerConfig`; `from_project` reads `[jobs]` and the resolved database URL. `register` and `registry_mut` add handlers to the shared `JobRegistry`; duplicate `NAME` values return `job.handler`. `with_mail` adds `fexu_mail_notice` if absent. `prepare` checks the SQLite file and `_fexu_jobs`, then returns a `Worker`. `run_until_ctrl_c` creates the Tokio runtime and runs until Ctrl+C or Unix SIGTERM.

The API neither migrates the database nor mounts a router. A missing SQLite file returns `job.database` without creating a file. A missing jobs table returns `job.migration.missing`; `jobs.enabled = false` returns `job.disabled`.

SQLite uses the existing pool with a connection. `effective_concurrency` is then 1, even if `[jobs].concurrency` is higher. For PostgreSQL, the upper limit remains 4. A PostgreSQL worker polls up to that many handler futures concurrently. The batch drains before the next poll or before returning an error. Multiple separate worker processes are also supported.

`fexu generate worker` writes `src/bin/worker.rs`. The file contains a compilable example `app_example`, which is replaced by `register_jobs` of its own app. An existing file is not overwritten. Windows and Linux use the same source code and `tokio::signal::ctrl_c`. A worker can also set up on `WorkerHost` by hand, without the generator.

## Start

```powershell
fexu worker
fexu worker --concurrency 2 --poll-ms 500
```

The CLI worker only registers `fexu_mail_notice`. Handlers of an app start `src/bin/worker.rs`. The CLI does not load any Rust code and no unknown Crate.

If the SQLite file is missing, it is not created. If `_fexu_jobs` is missing, the process ends with Exitcode 2 and `job.migration.missing`. `jobs.enabled = false` also terminates the worker with Exitcode 2. A clean stop signal ends with 0. A database error ends with 1.

Ctrl+C sets a stop flag on Windows and Linux; SIGTERM also does so on Unix. The worker does not claim a new job afterwards and ends the current execution. A poll wait notices the flag within 50ms and does not sit out the full `poll_ms`. A handler is not rolled back in the middle of an external effect. A killed process keeps its lease until `lease_expires_at`; a worker with the registered handler may reclaim that row only within the remaining attempt budget, and `JobContext::is_redelivery` is true. An exhausted expired lease becomes a dead letter instead. The previous token cannot mark the job succeeded.

## Polling evidence

In the development workspace, set [`FEXU_WORKER_HEARTBEAT_DIR`](../manual/how-to/deployment.md#check-worker-polling) to opt in. `Worker::run` requires a registered handler and creates an empty `fexu-worker-<uuid>.live` file after the first completed poll, including an idle poll. Each invocation has its own file. The worker refreshes its modification time at most once every five seconds after all active slots finish. Locked or failed claims do not refresh it. Handler retries and terminal failures can still complete a poll. A configured marker write failure stops the loop with `job.heartbeat` after the active batch finishes.

`prepare`, `run_once`, the web process and `/readyz` do not publish markers. `fexu_jobs::worker_heartbeat_recent()` returns `Ok(None)` when disabled. It accepts a regular empty marker with the expected name and modification time between now and 240 seconds ago. It skips malformed names, symlinks, future timestamps and stale markers. The interval accommodates the maximum 60-second idle sleep and 120-second handler timeout.

To check recovery, follow the [isolated outage drill](deployment.md#worker-outage-drill). Track the queued row as well as the poll timestamp. A worker can report a fresh poll while a job for an unregistered handler remains pending.

## Lease

The claim is a conditional `UPDATE`. The new line gets `lease_owner`, a new `lease_token` and `lease_expires_at`. Only the update that hits exactly one line owns the job. A second worker will not receive the same line until the lease has expired. Then `attempts` increases.

Job completion checks `lease_token`, `status = running` and `lease_expires_at >= now`. A mismatch returns `Finish::LostLease`, preventing the old worker from marking the job `succeeded`. A lease lasts at least the handler timeout plus five seconds, up to 600 seconds. Handler timeouts range from 1 to 120 seconds.

SQLite serializes write accesses. A locked write attempt provides `job.locked`. The worker tries the next run instead of saving the job as a success. The parallelism of a SQLite worker remains 1. PostgreSQL accepts 1 to 4 concurrent handlers per pass. The standard is 1.

## Limitations of execution

A handler timeout drops its future at a yield point. Code that would run after that point is not executed, but earlier external effects remain. Accepted SMTP messages cannot be recalled. `JobHandler` receives no cancellation signal, and independently spawned tasks may continue.

After the timeout, the worker saves `retry` with `job.timeout`. If the attempts are exhausted, the job `failed` with `job.attempts`.

If the worker loses the lease, `finish_success` provides `Finish::LostLease`. The old token does not set the job on `succeeded`. The handler may have already executed the external effect. The new owner executes it again.

Ctrl+C or Unix SIGTERM sets the stop flag between two claims. Already-started claims and handlers drain until their result or timeout. The current effect is not rolled back.

Delivery is at least once. An Exactly-once guarantee does not provide Fexu. Two processes cannot have the same due job both as a valid claim. After an expired lease, a second run can repeat the same effect.

## Configuration

`[jobs]` in `fexu.toml` is optional.

| Key | Default | Limit |
|---|---|---|
| `enabled` | `true` |Switches only the worker, not the web server|
| `poll_ms` | `1000` | 50 to 60000 |
| `concurrency` | `1` |1 to 4; for SQLite, the worker remains at 1|
| `lease_secs` | `60` | 5 to 600 |
| `max_attempts` | `5` | 1 to 20 |
| `retention_hours` | `168` | 1 to 2160 |
| `jitter` | `true` | Add jitter to retry backoff |

A project without `[jobs]` and without Worker starts as before.

Development worker registry captures the validated handler timeout once at registration and reuses it for lease sizing and execution. A stateful handler can no longer change its timeout after validation or between claim and execution. A regression test uses a handler that would otherwise return 900 seconds after its initial valid timeout. Existing timeout limits, delivery semantics and public signatures are unchanged. PR #380 passed all 14 retrieved CI jobs.

Development worker lease sizing rounds fractional handler timeouts up to whole seconds before adding the existing five-second margin. A shared SQLite/PostgreSQL regression verifies that a 1.5-second handler receives a seven-second lease at minimum configuration, sets the stop flag during execution, completes its claimed job and leaves the next job pending with zero attempts. The PostgreSQL check runs inside the existing required database contract. This regression checks cooperative stopping; PR #383 passed all 14 retrieved CI jobs.

PR #383 passed all 14 retrieved CI jobs. Its Linux logs also confirm that the pre-existing SQLite worker subprocess test passed: abrupt termination, lease recovery by a new worker, SIGTERM drain and a pending successor. The next development slice reuses that process contract against an isolated disposable PostgreSQL database and adds an explicit required CI invocation. It verifies a new lease token and owner, the second attempt succeeding and the following job staying pending. The existing SQLite coverage remains. Actual process recovery is Unix-only; Windows continues to exercise cooperative shutdown. PR #384 passed all 14 retrieved CI jobs, including both subprocess recovery tests.

Worker acceptance #87 is closed for the documented v0.3 scope. Final #384 CI passed all 14 jobs; Linux and PostgreSQL logs explicitly confirm both real Unix subprocess recovery tests. Standalone project worker, bounded retries/dead letters, idempotency, transactional enqueue, UTC/fixed/Berlin cron and cross-backend recovery are covered. At-least-once delivery remains; general IANA cron, real Windows signal tests and production deployment gates are not implied.
