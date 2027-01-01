#!/usr/bin/env bash
# Adds files to release v<version>, which the phone's job makes: waits for it.
#   .github/add-to-release.sh <version> <file>...
set -euo pipefail
v=$1; shift
for _ in $(seq 120); do
  gh release view "v$v" > /dev/null 2>&1 && exec gh release upload "v$v" "$@"
  sleep 20
done
echo "::error::there is no release v$v to add to (did the phone's job fail?)"; exit 1
