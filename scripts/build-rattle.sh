#!/usr/bin/env bash
# Builds the pinned Rattle compiler from source (third_party/rattle/rattle/build/rattle).
# A first build takes 4-6 hours and needs 32 GiB of memory. Pass a log path to keep output.
#
# Rattle's bootstrap needs GNU coreutils. Ubuntu 25.10+ defaults to uutils and installs
# GNU's as gnu-prefixed commands, so this puts unprefixed links to those first on PATH.
set -euo pipefail

repo=$(cd "$(dirname "$0")/.." && pwd)
rattle=$repo/third_party/rattle/rattle

if [ ! -f "$rattle/bootstrap.sh" ]; then
  git -C "$repo" submodule update --init third_party/rattle
fi

if ls --version 2>/dev/null | grep -q uutils; then
  shim=$repo/third_party/.gnu-coreutils
  mkdir -p "$shim"
  dpkg -L gnu-coreutils | grep -E '^/usr/bin/gnu' | while read -r gnu; do
    ln -sf "$gnu" "$shim/${gnu#/usr/bin/gnu}"
  done
  export PATH=$shim:$PATH
  echo "Using GNU coreutils from $shim"
fi
ls --version | head -1

(cd "$rattle/../antt" && rustup target add x86_64-unknown-linux-musl)

cd "$rattle"
if [ -x build/rattle ]; then
  echo "build/rattle exists; rebuilding from it"
  exec ./bootstrap.sh build/rattle
fi
exec ./bootstrap.sh
