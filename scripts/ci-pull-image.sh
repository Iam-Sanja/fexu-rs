#!/usr/bin/env bash
# Retry only image acquisition, never container startup or test execution.
set -euo pipefail

if [[ $# -ne 1 || -z "$1" ]]; then
    echo "Usage: $0 IMAGE" >&2
    exit 2
fi
image=$1
for attempt in 1 2 3; do
    echo "Pulling $image (attempt $attempt/3)"
    if timeout 90s docker pull "$image"; then
        exit 0
    else
        status=$?
    fi
    if [[ "$attempt" -lt 3 ]]; then
        sleep "$((attempt * 5))"
    fi
done
echo "Docker image pull failed after 3 attempts: $image (exit $status)" >&2
exit "$status"
