#!/usr/bin/env bash
# Mock only the downloader and delay; never contact a registry.
set -euo pipefail
script_dir=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
export PATH="$work:$PATH"
export PULL_COUNT="$work/count" PULL_ARGS="$work/args" DELAYS="$work/delays"
cat > "$work/docker" <<'MOCK'
#!/usr/bin/env bash
set -eu
printf '%s\n' "$*" >> "$PULL_ARGS"
count=$(cat "$PULL_COUNT")
count=$((count + 1))
echo "$count" > "$PULL_COUNT"
if (( count <= FAIL_COUNT )); then
    exit 42
fi
MOCK
cat > "$work/sleep" <<'MOCK'
#!/usr/bin/env bash
printf '%s\n' "$*" >> "$DELAYS"
MOCK
chmod +x "$work/docker" "$work/sleep"
for failures in 0 1 2 3; do
    export FAIL_COUNT=$failures
    echo 0 > "$PULL_COUNT"
    : > "$PULL_ARGS"
    : > "$DELAYS"
    status=0
    bash "$script_dir/ci-pull-image.sh" postgres:17 || status=$?
    if (( failures == 3 )); then
        [[ "$status" == 42 ]]
        expected=3
    else
        [[ "$status" == 0 ]]
        expected=$((failures + 1))
    fi
    [[ "$(cat "$PULL_COUNT")" == "$expected" ]]
    [[ "$(wc -l < "$PULL_ARGS")" -eq "$expected" ]]
    [[ "$(grep -Fxc 'pull postgres:17' "$PULL_ARGS")" -eq "$expected" ]]
    [[ "$(wc -l < "$DELAYS")" -eq "$((expected - 1))" ]]
    if (( expected >= 2 )); then
        [[ "$(head -n 1 "$DELAYS")" == 5 ]]
    fi
    if (( expected == 3 )); then
        [[ "$(tail -n 1 "$DELAYS")" == 10 ]]
    fi
done
status=0
bash "$script_dir/ci-pull-image.sh" || status=$?
[[ "$status" == 2 ]]
echo "Bounded Docker image download retry contract passed."
