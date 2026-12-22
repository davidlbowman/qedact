#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."

docker compose up -d --wait lgtm mock-llm qedact >/dev/null
docker compose run --rm --no-deps promptcheck
