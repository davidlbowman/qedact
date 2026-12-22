#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."

rattle=${RATTLE_FOLDER:-third_party/rattle/rattle}
if [ ! -x "$rattle/build/rattle" ]; then
    cat >&2 <<'MESSAGE'
The playground is built with the Rattle compiler, which isn't built here yet.
Building it takes 4 to 6 hours on 12 cores and needs 32 GiB of memory. It's needed once:

  ./scripts/build-rattle.sh

Then run make demo again.
MESSAGE
    exit 1
fi

bazel build //apps/playground
exec ./bazel-bin/apps/playground/playground
