#!/usr/bin/env bash
# Ubuntu-hosted CI only: PostgreSQL client comes from Ubuntu archives.
# Restrict APT to the signed Ubuntu sources without changing runner configuration.
set -euo pipefail

sources=/etc/apt/sources.list.d/ubuntu.sources
if [[ ! -r "$sources" ]]; then
    echo "Expected Ubuntu archive sources are missing: $sources" >&2
    exit 1
fi

options=(-o "Dir::Etc::sourcelist=$sources" -o "Dir::Etc::sourceparts=-")
sudo apt-get "${options[@]}" -o APT::Update::Error-Mode=any update -qq
sudo apt-get "${options[@]}" install -y -qq postgresql-client
