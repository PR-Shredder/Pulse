#!/usr/bin/env bash
# The version is raised for every system at once, by ../bump-version.sh.
exec "$(dirname "$0")/../bump-version.sh" "$@"
