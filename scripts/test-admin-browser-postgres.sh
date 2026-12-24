#!/usr/bin/env bash
# Run only against our own disposable database and loopback admin fixture.
set -euo pipefail
root="$(cd "$(dirname "$0")/.." && pwd)"
cd "$root/tests/browser"
work="$(mktemp -d)"
container=
server=
cleanup() {
  if [[ -n "$server" ]]; then
    kill "$server" 2>/dev/null || true
    wait "$server" 2>/dev/null || true
  fi
  if [[ -n "$container" ]]; then
    docker rm -fv "$container" >/dev/null
  fi
  rm -rf "$work"
}
trap cleanup EXIT

image=postgres:16
if ! docker image inspect "$image" >/dev/null 2>&1; then
  if command -v timeout >/dev/null; then
    bash "$root/scripts/ci-pull-image.sh" "$image"
  else
    # Keep local runs working on systems without GNU timeout.
    docker pull "$image"
  fi
fi

POSTGRES_PASSWORD="$(openssl rand -hex 24)"
export POSTGRES_PASSWORD
container="$(docker run --pull=never -d -e POSTGRES_PASSWORD -e POSTGRES_DB=fexu_test_browser \
  -p 127.0.0.1::5432 "$image")"
port="$(docker port "$container" 5432/tcp)"
[[ "$port" =~ ^127\.0\.0\.1:[0-9]+$ ]]
for attempt in {1..60}; do
  if docker exec "$container" pg_isready -q -h 127.0.0.1 -U postgres -d fexu_test_browser; then
    break
  fi
  sleep 1
done
docker exec "$container" pg_isready -h 127.0.0.1 -U postgres -d fexu_test_browser

FEXU_BROWSER_ADMIN_PASSWORD="$(openssl rand -hex 16)"
export FEXU_BROWSER_ADMIN_PASSWORD
export FEXU_ADMIN_BROWSER_BASE_URL=http://127.0.0.1:4175
DATABASE_URL="postgres://postgres:$POSTGRES_PASSWORD@$port/fexu_test_browser" \
  BIND_ADDRESS=127.0.0.1:4175 cargo run --locked -p admin-browser --bin admin-browser \
  --manifest-path "$root/Cargo.toml" >"$work/admin.log" 2>&1 &
server=$!
unset POSTGRES_PASSWORD

for attempt in {1..180}; do
  if ! kill -0 "$server" 2>/dev/null; then
    echo "PostgreSQL admin fixture exited before readiness" >&2
    exit 1
  fi
  if curl -fs "$FEXU_ADMIN_BROWSER_BASE_URL/admin/login" >/dev/null; then
    break
  fi
  sleep 2
done
curl -fsS "$FEXU_ADMIN_BROWSER_BASE_URL/admin/login" >/dev/null
kill -0 "$server"
npx playwright test --project=admin-relations --forbid-only --reporter=list

# The keyboard test creates one timestamped item and retries the same POST.
totals="$(docker exec -i "$container" psql -XAt -v ON_ERROR_STOP=1 -U postgres -d fexu_test_browser <<'SQL'
SELECT count(*), count(*) FILTER (WHERE shelves.name = 'Regal 01')
FROM items LEFT JOIN shelves ON shelves.id = items.shelf_id
WHERE items.name LIKE 'Retry %';
SQL
)"
if [[ "$totals" != "1|1" ]]; then
  echo "Expected one retry item on Regal 01, got $totals" >&2
  exit 1
fi
echo "PASS: PostgreSQL retained exactly one retry item on Regal 01"
