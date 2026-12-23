#!/usr/bin/env bash
# Disposable CI stack only. Never adopt an existing Compose project.
set -euo pipefail
root="$(cd "$(dirname "$0")/.." && pwd)"
work="$(mktemp -d)"
chmod 700 "$work"
project="fexu-smoke-$(python3 -c 'import secrets; print(secrets.token_hex(8))')"
export FEXU_DRILL_IMAGE="$project-app"
compose=(docker compose --project-name "$project" --file "$root/deploy/compose.yaml"
  --file "$root/deploy/compose.worker-test.yaml")
recovery=("${compose[@]}" --file "$root/deploy/compose.restore-test.yaml")
export POSTGRES_PASSWORD="$(python3 -c 'import secrets; print(secrets.token_hex(24))')"
export FEXU_APP_PASSWORD="$(python3 -c 'import secrets; print(secrets.token_hex(24))')"
export FEXU_CSRF_SECRET="$(python3 -c 'import secrets; print(secrets.token_hex(32))')"
export FEXU_MFA_KEY="$(python3 -c 'import secrets; print(secrets.token_hex(32))')"
export FEXU_PASSWORD="$(python3 -c 'import secrets; print("Fixture!" + secrets.token_hex(24))')"
export NO_PROXY=localhost,127.0.0.1
lan_container=
lan_network=
cleanup() {
  local status=$?
  if [[ "$status" -ne 0 ]]; then
    "${compose[@]}" ps || true
    "${compose[@]}" logs --tail=60 app proxy worker || true
    if [[ -f "$work/check.log" ]]; then
      # Show only diagnostic codes, never connection strings or configuration.
      awk '/^\[(ERROR|OK|WARN)\] / {print $1, $2}' "$work/check.log" >&2
    fi
  fi
  if [[ -n "$lan_container" ]]; then docker rm -fv "$lan_container" >/dev/null || true; fi
  if [[ -n "$lan_network" ]]; then docker network rm "$lan_network" >/dev/null || true; fi
  "${recovery[@]}" down --volumes --remove-orphans || true
  docker image rm "$FEXU_DRILL_IMAGE" >/dev/null 2>&1 || true
  rm -rf "$work"
}
trap cleanup EXIT
"${compose[@]}" config --quiet
"${recovery[@]}" config --quiet
"${compose[@]}" build app
"${compose[@]}" up -d --wait db
# Use the owner for migrations, fixture user setup and the offline dump/restore.
owner_url="postgres://fexu:${POSTGRES_PASSWORD}@db:5432/fexu_test_deploy"
"${compose[@]}" run --rm --no-deps -e DATABASE_URL="$owner_url" app \
  fexu migrate up --migrations-dir /home/fexu/migrations
"${compose[@]}" run --rm --no-deps -e DATABASE_URL="$owner_url" -e FEXU_PASSWORD app \
  fexu admin create-user --email deploy-admin@example.test --staff --superuser
"${compose[@]}" up -d --wait app proxy

# Ensure neither application nor database has a host-published port.
for service in db app; do
  container="$("${compose[@]}" ps -q "$service")"
  test -n "$container"
  docker inspect "$container" --format '{{json .HostConfig.PortBindings}}' |
    python3 -c 'import json,sys; assert not json.load(sys.stdin), "unexpected host port binding"'
done
# Test the actual runtime role, not the migration owner.
"${compose[@]}" exec -T -e PGPASSWORD="$FEXU_APP_PASSWORD" db \
  psql -h 127.0.0.1 -U fexu_app -d fexu_test_deploy -v ON_ERROR_STOP=1 -Atc \
  "SELECT count(*) FROM _fexu_users WHERE email = 'deploy-admin@example.test';" | grep -Fx 1
if "${compose[@]}" exec -T -e PGPASSWORD="$FEXU_APP_PASSWORD" db \
  psql -h 127.0.0.1 -U fexu_app -d fexu_test_deploy -v ON_ERROR_STOP=1 \
  -c 'CREATE TABLE fexu_runtime_must_not_create (id integer);' >"$work/ddl.log" 2>&1; then
  echo "runtime role can create tables" >&2
  exit 1
fi
grep -qi 'permission denied' "$work/ddl.log"

base="https://localhost:8443"
# Trust only the test proxy's CA; never use curl -k.
for _ in $(seq 1 60); do
  if "${compose[@]}" exec -T proxy cat /data/caddy/pki/authorities/local/root.crt >"$work/ca.pem" 2>/dev/null &&
      curl --noproxy '*' --cacert "$work/ca.pem" -fsS --max-time 5 "$base/readyz" >/dev/null; then
    break
  fi
  sleep 1
done
export SSL_CERT_FILE="$work/ca.pem"
curl --noproxy '*' --cacert "$SSL_CERT_FILE" -fsS --max-time 10 "$base/healthz"
curl --noproxy '*' --cacert "$SSL_CERT_FILE" -fsS --max-time 10 "$base/readyz"
curl --noproxy '*' --cacert "$SSL_CERT_FILE" -fsS --max-time 10 "$base/static/css/app.css" >/dev/null

# Verify actual structured access events, not only a helper's return value.
log_probe="fexu-log-probe-$(python3 -c 'import secrets; print(secrets.token_hex(8))')"
curl --noproxy '*' --cacert "$SSL_CERT_FILE" -fsS --max-time 10 \
  -H "x-request-id: $log_probe" "$base/healthz?token=fixture-query-secret" >/dev/null
curl --noproxy '*' --cacert "$SSL_CERT_FILE" -sS --max-time 10 \
  -H "x-request-id: $log_probe" "$base/fixture-path-secret?token=fixture-query-secret" >/dev/null
curl --noproxy '*' --cacert "$SSL_CERT_FILE" -sS --max-time 10 \
  -H "x-request-id: $log_probe" "$base/static/fixture-path-secret?token=fixture-query-secret" >/dev/null
"${compose[@]}" logs --no-color --no-log-prefix app >"$work/access.log"
python3 - "$work/access.log" "$log_probe" <<'PY'
import json
import sys
from pathlib import Path
events = []
for line in Path(sys.argv[1]).read_text(encoding="utf-8").splitlines():
    try:
        event = json.loads(line)
    except ValueError:
        continue
    fields = event.get("fields", {})
    if fields.get("request_id") == sys.argv[2] and fields.get("message") == "http request":
        events.append(fields)
assert any(e.get("path") == "/healthz" and e.get("status") == 200 for e in events), "missing health access event"
assert any(e.get("path") == "<unmatched>" and e.get("status") == 404 for e in events), "missing redacted unmatched access event"
assert any(e.get("path") == "/static/{*path}" and e.get("status") == 404 for e in events), "missing redacted dynamic route event"
assert not any("fixture-query-secret" in str(e) or "fixture-path-secret" in str(e) for e in events), "raw request values leaked"
print("PASS: structured request logs redact unmatched paths and query values")
PY

python3 - "$root/scripts" "$base" "$work/session" <<'PY'
import json
import os
import sys
import urllib.parse
from pathlib import Path
sys.path.insert(0, sys.argv[1])
from v012_fullstack_upgrade_lib import HttpClient

base = sys.argv[2]
email = "deploy-admin@example.test"
password = os.environ["FEXU_PASSWORD"]
body = json.dumps({"email": email, "password": password}).encode()
client = HttpClient(base)
status, _, _ = client.request("POST", "/auth/login", headers={
    "Content-Type": "application/json", "Origin": "https://foreign.invalid",
    "X-Forwarded-Host": "localhost:8443", "X-Forwarded-Proto": "https",
}, body=body)
assert status == 403 and not client.cookie("fexu_session"), "foreign origin accepted"
client = HttpClient(base)
status, _, _ = client.request("GET", "/admin/login")
assert status == 200 and client.cookie("fexu_login_csrf"), "missing native login proof"
invalid_body = urllib.parse.urlencode({
    "csrf_token": "incorrect", "email": email, "password": password, "next": "/admin",
}).encode()
status, _, _ = client.request("POST", "/admin/login", headers={
    "Content-Type": "application/x-www-form-urlencoded", "Origin": base, "Referer": base + "/admin/login",
}, body=invalid_body)
assert status == 403 and not client.cookie("fexu_session"), "incorrect login CSRF accepted"
client = HttpClient(base)
session = client.login(email, password, base)
assert any(c.name == "fexu_session" and c.secure for c in client.jar), "session cookie not Secure"
Path(sys.argv[3]).write_text(session, encoding="utf-8")
PY
python3 "$root/scripts/v012_fullstack_upgrade_runner.py" session-check -- "$base" "$(cat "$work/session")" deploy-admin@example.test
# A writable media volume must survive application container recreation.
"${compose[@]}" exec -T app sh -c 'test "$(id -u)" -ne 0 && printf fixture > /home/fexu/media/.deployment-probe'
"${compose[@]}" stop db
curl --noproxy '*' --cacert "$SSL_CERT_FILE" -fsS --max-time 10 "$base/healthz"
status="$(curl --noproxy '*' --cacert "$SSL_CERT_FILE" -sS --max-time 60 -o /dev/null -w '%{http_code}' "$base/readyz")"
test "$status" = 503
"${compose[@]}" up -d --wait db
# SIGTERM should yield a normal exit, rather than Docker's forced SIGKILL.
app_id="$("${compose[@]}" ps -q app)"
"${compose[@]}" stop -t 30 app
test "$(docker inspect "$app_id" --format '{{.State.ExitCode}}')" = 0
"${compose[@]}" up -d --no-deps --force-recreate --wait app
# Recreate proxy to avoid any stale upstream connection or DNS cache.
"${compose[@]}" up -d --no-deps --force-recreate --wait proxy
for _ in $(seq 1 60); do
  if curl --noproxy '*' --cacert "$SSL_CERT_FILE" -fsS --max-time 5 "$base/readyz" >/dev/null; then
    break
  fi
  sleep 1
done
curl --noproxy '*' --cacert "$SSL_CERT_FILE" -fsS --max-time 10 "$base/readyz"
"${compose[@]}" exec -T app sh -c 'test "$(cat /home/fexu/media/.deployment-probe)" = fixture'
python3 "$root/scripts/v012_fullstack_upgrade_runner.py" session-check -- "$base" "$(cat "$work/session")" deploy-admin@example.test

# The worker and diagnostic containers share only the private poll volume and
# the per-run database. No external SMTP transport or production jobs are used.
runtime_sql() {
  local database=$1
  shift
  "${compose[@]}" exec -T -e PGPASSWORD="$FEXU_APP_PASSWORD" db \
    psql -X -qAt -h 127.0.0.1 -U fexu_app -d "$database" -v ON_ERROR_STOP=1 "$@"
}

if [[ "${FEXU_TEST_HTTPS_BROWSER:-0}" == 1 ]]; then
  # Trust this project's Caddy CA only in the temporary Chromium home.
  browser_home="$work/browser"
  nss="$browser_home/.pki/nssdb"
  mkdir -p "$nss" "$browser_home/.local/share/pki"
  ln -s "$nss" "$browser_home/.local/share/pki/nssdb"
  certutil -N --empty-password -d "sql:$nss"
  certutil -A -d "sql:$nss" -n compose-ca -t "C,," -i "$work/ca.pem"
  node "$root/tests/browser/deployment-admin.cjs" "$browser_home"
  test "$(runtime_sql fexu_test_deploy -c "SELECT count(*) FROM categories WHERE name = 'Proxy browser'")" = 1
  echo "PASS: one category persisted after the HTTPS browser checks"

  # Separate development server on an isolated virtual LAN. The Linux runner
  # reaches its non-loopback IP directly, without a proxy or published port.
  lan_network="$(docker network create --internal "$project-lan")"
  lan_password="Fixture!$(openssl rand -hex 24)"
  lan_container="$(FEXU_PASSWORD="$lan_password" docker run -d --network "$lan_network" \
    -e 'DATABASE_URL=sqlite:///tmp/lan.sqlite3?mode=rwc' \
    -e FEXU_PASSWORD "$FEXU_DRILL_IMAGE" sh -ec '
      ip="$(hostname -i)"
      export FEXU_ALLOWED_ORIGINS="http://$ip:8080"
      fexu migrate up --migrations-dir /home/fexu/migrations
      fexu admin create-user --email deploy-admin@example.test --staff --superuser
      unset FEXU_PASSWORD
      exec myshop
    ')"
  lan_ip="$(docker inspect -f '{{range .NetworkSettings.Networks}}{{.IPAddress}}{{end}}' "$lan_container")"
  [[ "$lan_ip" =~ ^[0-9]+\.[0-9]+\.[0-9]+\.[0-9]+$ ]]
  for _ in {1..60}; do
    if curl --noproxy '*' -fs --max-time 2 "http://$lan_ip:8080/readyz" >/dev/null; then
      break
    fi
    if [[ "$(docker inspect -f '{{.State.Running}}' "$lan_container")" != true ]]; then
      echo "LAN fixture exited during startup" >&2
      exit 1
    fi
    sleep 1
  done
  curl --noproxy '*' -fsS --max-time 5 "http://$lan_ip:8080/readyz" >/dev/null
  FEXU_PASSWORD="$lan_password" node "$root/tests/browser/deployment-admin.cjs" "$browser_home" "$lan_ip"
fi

check_poll() {
  local expected=$1 result=0
  "${compose[@]}" run --rm --no-deps -T worker-check >"$work/check.log" 2>&1 || result=$?
  if [[ "$expected" == recent ]]; then
    [[ "$result" == 0 ]] && grep -Fq '[OK] deploy.worker ' "$work/check.log"
  else
    [[ "$result" == 1 ]] &&
      grep -Fq '[ERROR] deploy.worker No recent worker poll.' "$work/check.log" &&
      [[ "$(grep -c '^\[ERROR\]' "$work/check.log")" == 1 ]]
  fi
}
start_worker() {
  "${compose[@]}" up -d --no-deps --force-recreate worker
  for _ in $(seq 1 15); do
    if check_poll recent; then
      return 0
    fi
    sleep 1
  done
  echo "worker did not produce fresh polling evidence" >&2
  return 1
}

start_worker
"${compose[@]}" exec -T worker sh -ec 'test "$(id -u)" -ne 0 && test -w "$FEXU_WORKER_HEARTBEAT_DIR"'
"${compose[@]}" run --rm --no-deps -T worker-check sh -ec \
  'test "$(id -u)" -ne 0 && test -r "$FEXU_WORKER_HEARTBEAT_DIR" && test ! -w "$FEXU_WORKER_HEARTBEAT_DIR"'
worker_id="$("${compose[@]}" ps -q worker)"
"${compose[@]}" kill -s SIGKILL worker
test "$(docker wait "$worker_id")" = 137
# A hard stop leaves a marker. Verify the four-minute window on a real clock.
check_poll recent
job_id="$(runtime_sql fexu_test_deploy <<'SQL'
INSERT INTO _fexu_jobs
  (id, handler, payload_version, payload, status, created_at, available_at, attempts, max_attempts)
VALUES
  (gen_random_uuid(), 'fexu_mail_notice', 1,
   '{"kind":"security_notice","to":"probe@example.test","locale":"en","summary":"Recovery probe"}',
   'pending', extract(epoch FROM now())::bigint, extract(epoch FROM now())::bigint, 0, 3)
RETURNING id;
SQL
)"
[[ "$job_id" =~ ^[0-9a-f-]{36}$ ]]
job_state() {
  runtime_sql fexu_test_deploy -v probe_id="$job_id" <<'SQL'
SELECT status, attempts FROM _fexu_jobs WHERE id = :'probe_id';
SQL
}
test "$(job_state)" = 'pending|0'
echo "Waiting for the crashed worker's 240-second marker to expire"
sleep 241
check_poll expired
test "$(job_state)" = 'pending|0'
curl --noproxy '*' --cacert "$SSL_CERT_FILE" -fsS --max-time 10 "$base/readyz"
echo "PASS: stale worker poll fails deployment while web readiness stays healthy"

start_worker
for _ in $(seq 1 30); do
  if [[ "$(job_state)" == 'succeeded|1' ]]; then
    break
  fi
  sleep 1
done
test "$(job_state)" = 'succeeded|1'
replacement_id="$("${compose[@]}" ps -q worker)"
test "$replacement_id" != "$worker_id"
"${compose[@]}" stop -t 30 worker
test "$(docker inspect "$replacement_id" --format '{{.State.ExitCode}}')" = 0
check_poll expired
# Only the first worker's stale marker should remain.
"${compose[@]}" run --rm --no-deps -T worker-check sh -ec '
  set -- "$FEXU_WORKER_HEARTBEAT_DIR"/fexu-worker-*.live
  test "$#" -eq 1 && test -f "$1"
'
echo "PASS: replacement worker drained the pending notice in one attempt and cleared its marker on SIGTERM"

# Interrupt the authenticated parent + inline order transaction in this project only.
order_state() {
  runtime_sql "$1" <<'SQL'
SELECT (SELECT count(*) FROM orders),
       (SELECT count(*) FROM order_lines),
       count(*) FILTER (WHERE l.product = 'Apple' AND l.quantity = 2 AND l.unit_price = 199),
       count(*) FILTER (WHERE l.product = 'Pear' AND l.quantity = 1 AND l.unit_price = 249)
FROM orders o JOIN order_lines l ON o.id = l.order_id
WHERE o.customer = 'Restart fixture' AND o.status = 'pending';
SQL
}

test "$(order_state fexu_test_deploy)" = '0|0|0|0'
# Bound the hold even if the driver exits. SHARE permits reads and blocks inserts.
runtime_sql fexu_test_deploy -c "
  BEGIN;
  SET LOCAL lock_timeout = '5s';
  LOCK TABLE order_lines IN SHARE MODE;
  SELECT pg_sleep(30);
  ROLLBACK;" >/dev/null &
holder=$!
for _ in $(seq 1 15); do
  blocker="$(runtime_sql fexu_test_deploy -c "
    SELECT pid FROM pg_locks WHERE database = (SELECT oid FROM pg_database WHERE datname = current_database())
      AND relation = 'order_lines'::regclass AND mode = 'ShareLock' AND granted;")"
  [[ -n "$blocker" ]] && break
  sleep 0.2
done
[[ "$blocker" =~ ^[0-9]+$ ]]

app_id="$("${compose[@]}" ps -q app)"
python3 "$root/scripts/deployment_order_probe.py" "$work/session" interrupt &
request=$!
# Require the SAME backend to hold the parent write lock and wait for our
# line lock. Never treat a slow client or a validation error as a crash test.
for _ in $(seq 1 30); do
  writer="$(runtime_sql fexu_test_deploy -v blocker="$blocker" <<'SQL'
SELECT parent.pid
FROM pg_locks parent JOIN pg_locks child USING (pid, database)
WHERE parent.database = (SELECT oid FROM pg_database WHERE datname = current_database())
  AND parent.relation = 'orders'::regclass AND parent.granted
  AND parent.mode = 'RowExclusiveLock'
  AND child.relation = 'order_lines'::regclass AND NOT child.granted
  AND child.mode = 'RowExclusiveLock'
  AND :'blocker'::int = ANY(pg_blocking_pids(parent.pid));
SQL
)"
  [[ -n "$writer" ]] && break
  sleep 0.2
done
if [[ ! "$writer" =~ ^[0-9]+$ ]]; then
  echo "order write never reached the expected transaction boundary" >&2
  exit 1
fi
echo "PASS: order transaction holds the parent write lock and waits on order_lines"
"${compose[@]}" kill -s SIGKILL app
test "$(docker wait "$app_id")" = 137
wait "$request"
wait "$holder"
# Wait for PostgreSQL to observe the disconnect before inspecting committed rows.
for _ in $(seq 1 20); do
  remaining="$(runtime_sql fexu_test_deploy -v writer="$writer" <<'SQL'
SELECT count(*) FROM pg_stat_activity WHERE pid = :'writer'::int;
SQL
)"
  [[ "$remaining" == 0 ]] && break
  sleep 0.2
done
test "$remaining" = 0
test "$(order_state fexu_test_deploy)" = '0|0|0|0'
echo "PASS: interrupted transaction left no order or lines"

"${compose[@]}" up -d --no-deps --force-recreate --wait app
test "$("${compose[@]}" ps -q app)" != "$app_id"
"${compose[@]}" up -d --no-deps --force-recreate --wait proxy
curl --noproxy '*' --cacert "$SSL_CERT_FILE" -fsS --max-time 10 \
  --retry 10 --retry-delay 1 --retry-connrefused "$base/readyz"
test "$(order_state fexu_test_deploy)" = '0|0|0|0'
python3 "$root/scripts/deployment_order_probe.py" "$work/session" lose-response
test "$(order_state fexu_test_deploy)" = '1|2|1|1'
python3 "$root/scripts/deployment_order_probe.py" "$work/session" replay
test "$(order_state fexu_test_deploy)" = '1|2|1|1'
echo "PASS: one order committed despite a discarded response, replay returned 409"

check_create_key() {
  python3 "$root/scripts/deployment_order_probe.py" "$work/session" "$1"
  local totals
  totals="$(runtime_sql "$2" <<'SQL'
SELECT count(*), count(*) FILTER (WHERE name IN ('Probe A', 'Probe B'))
FROM categories WHERE name IN ('Probe A', 'Probe B', 'Probe C');
SQL
)"
  test "$totals" = '1|1'
}
check_create_key race fexu_test_deploy
echo "PASS: concurrent admin creates with one key returned 201 and 409"

# Exercise the real upload route and keep credentials in the private work directory.
media_probe() {
  python3 - "$root/scripts" "$base" "$work" "$1" <<'PY'
import json
import secrets
import sys
import uuid
from pathlib import Path
sys.path.insert(0, sys.argv[1])
from v012_fullstack_upgrade_lib import HttpClient

base, work, phase = sys.argv[2], Path(sys.argv[3]), sys.argv[4]
client = HttpClient(base)
owner = {"Cookie": "fexu_session=" + (work / "session").read_text()}
if phase == "before":
    status, _, body = client.request("GET", "/auth/csrf", headers=owner)
    assert status == 200, f"CSRF request returned {status}"
    payload = ("Private recovery fixture " + secrets.token_hex(32)).encode()
    status, _, reply = client.request("POST", "/uploads", headers={
        **owner, "Origin": base, "x-csrf-token": json.loads(body)["csrf_token"],
        "Content-Type": "text/plain", "x-original-name": "recovery.txt",
    }, body=payload)
    assert status == 200, f"fixture upload returned {status}"
    (work / "upload-id").write_text(str(uuid.UUID(json.loads(reply)["id"])))
    (work / "payload").write_bytes(payload)

path = "/uploads/" + (work / "upload-id").read_text()
status, headers, content = client.request("GET", path, headers=owner)
assert status == 200 and content == (work / "payload").read_bytes(), "owner download mismatch"
assert "recovery.txt" in headers["content-disposition"], "filename metadata missing"
status, _, _ = HttpClient(base).request("GET", path)
assert status == 401, f"anonymous download returned {status}"
print(f"PASS: owner download and anonymous denial {phase} restore")
PY
}

media_probe before
"${compose[@]}" stop -t 30 proxy app
writers="$("${compose[@]}" ps --status running -q app worker)"
test -z "$writers"
# Use only the database and volumes created for this invocation. Keep all writers
# offline from the start of the dump through verification of the restored files.
db_exec=("${compose[@]}" exec -T db)
media_run=("${recovery[@]}" run --rm --no-deps -T)
"${db_exec[@]}" pg_dump -U fexu -Fc fexu_test_deploy >"$work/database.dump"
"${media_run[@]}" media-source sh -ec '
  test "$(id -u)" -ne 0
  test ! -w .
  test -f .deployment-probe
  tar -cf - .
' >"$work/media.tar"
(cd "$work" && sha256sum database.dump media.tar >snapshot.sha256)
verify_snapshot() {
  (cd "$1" && sha256sum --check --status -) <"$work/snapshot.sha256"
}
# Reject a damaged copy before creating the destination database or writing media.
mkdir "$work/damaged"
ln "$work/database.dump" "$work/damaged/database.dump"
head -c 64 "$work/media.tar" >"$work/damaged/media.tar"
if verify_snapshot "$work/damaged"; then
  echo "truncated archive passed verification" >&2
  exit 1
fi
verify_snapshot "$work"

"${db_exec[@]}" createdb -U fexu fexu_test_recovered
"${db_exec[@]}" pg_restore -U fexu -d fexu_test_recovered \
  --exit-on-error --single-transaction <"$work/database.dump"
"${media_run[@]}" media-target sh -ec '
  test "$(id -u)" -ne 0
  entries=$(ls -A)
  test -z "$entries"
  tar --no-same-owner --keep-old-files -xf -
  test "$(cat .deployment-probe)" = fixture
' <"$work/media.tar"
# Compare every regular file, including sidecars and dotfiles, before boot.
for service in media-source media-target; do
  "${media_run[@]}" "$service" sh -ec 'find . -type f -exec sha256sum {} +' |
    LC_ALL=C sort >"$work/$service.hashes"
done
test -s "$work/media-source.hashes"
cmp "$work/media-source.hashes" "$work/media-target.hashes"
echo "PASS: paired PostgreSQL and media restore, damaged archive rejection and matching file hashes"

"${recovery[@]}" up -d --no-deps --force-recreate --wait app
"${recovery[@]}" exec -T app sh -ec '
  test "${DATABASE_URL##*/}" = fexu_test_recovered
  test -w /home/fexu/media
'
restored_id="$("${recovery[@]}" ps -q app)"
mount="$(docker inspect "$restored_id" --format '{{range .Mounts}}{{if eq .Destination "/home/fexu/media"}}{{.Name}}{{end}}{{end}}')"
test "$mount" = "${project}_recovered_media"
"${recovery[@]}" up -d --no-deps --force-recreate --wait proxy
curl --noproxy '*' --cacert "$SSL_CERT_FILE" -fsS --max-time 10 \
  --retry 10 --retry-delay 1 --retry-connrefused "$base/readyz"
media_probe after
check_create_key restored fexu_test_recovered
echo "PASS: restored admin API rejected a changed payload with the same create key"
python3 "$root/scripts/deployment_order_probe.py" "$work/session" replay
test "$(order_state fexu_test_recovered)" = '1|2|1|1'
echo "PASS: restored database rejected draft replay and retained one order with both lines"

echo "PASS: disposable Compose TLS, runtime role, database outage, graceful exit and volume/session persistence"
