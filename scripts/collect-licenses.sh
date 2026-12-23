#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."

out=$1
rattle=third_party/rattle/rattle

section() {
    printf '\n\n======== %s ========\n\n' "$1"
    cat "$2"
}

{
    echo "The licenses and notices of the work that QEDact's binaries contain. NOTICE says which parts come from where."
    for license in licenses/*.txt; do
        section "$(basename "$license" .txt)" "$license"
    done
    section "Rattle: notice" third_party/rattle/NOTICE
    section "Rattle: license" third_party/rattle/LICENSE
    section "Rattle: work it adapts or follows" "$rattle/NOTICE"
    while read -r license; do
        section "Rattle's ${license#"$rattle"/}" "$license"
    done < <(find "$rattle/library" "$rattle/third_party" -type f \( -iname 'license*' -o -iname 'copying*' -o -iname 'notice*' \) | LC_ALL=C sort)
} >"$out"
