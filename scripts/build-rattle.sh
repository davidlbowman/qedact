#!/usr/bin/env bash
set -euo pipefail

repo=$(cd "$(dirname "$0")/.." && pwd)
rattle=$repo/third_party/rattle/rattle

if [ ! -f "$rattle/bootstrap.sh" ]; then
    git -C "$repo" submodule update --init third_party/rattle
fi

if ls --version 2>/dev/null | grep -q uutils; then
    gnu_coreutils_shim=$repo/third_party/.gnu-coreutils
    mkdir -p "$gnu_coreutils_shim"
    dpkg -L gnu-coreutils | grep -E '^/usr/bin/gnu' | while read -r gnu; do
        ln -sf "$gnu" "$gnu_coreutils_shim/${gnu#/usr/bin/gnu}"
    done
    export PATH=$gnu_coreutils_shim:$PATH
    echo "Using GNU coreutils from $gnu_coreutils_shim"
fi
ls --version | head -1

(cd "$rattle/../antt" && rustup target add x86_64-unknown-linux-musl)

cd "$rattle"
if [ -x build/rattle ]; then
    echo "build/rattle exists; rebuilding from it"
    exec ./bootstrap.sh build/rattle
fi
exec ./bootstrap.sh
