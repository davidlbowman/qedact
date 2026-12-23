#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."

rattle=${RATTLE_FOLDER:-third_party/rattle/rattle}
if [ ! -x "$rattle/build/rattle" ] && [ -x dist/download/playground ]; then
    exec ./dist/download/playground
fi
if [ ! -x "$rattle/build/rattle" ]; then
    cat >&2 <<'MESSAGE'
There is no playground here yet. To download one, already built:

  make download

To build it yourself you need the Rattle compiler. That takes 4 to 6 hours on 12 cores and needs 32 GiB of memory. It's needed once:

  ./scripts/build-rattle.sh

Then run make demo again.
MESSAGE
    exit 1
fi

bazel build //apps/playground
exec ./bazel-bin/apps/playground/playground
