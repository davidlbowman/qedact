#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."

version=${1:?usage: scripts/release-notes.sh VERSION}
notes=$(awk -v heading="## $version" '/^## / { inside = ($0 == heading); next } inside' docs/changelog.md)
[[ -n ${notes//[[:space:]]/} ]] || { echo "docs/changelog.md says nothing about $version" >&2; exit 1; }
echo "$notes"
