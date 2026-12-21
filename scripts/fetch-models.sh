#!/usr/bin/env bash
# Downloads the two name models into models/, at pinned revisions, and checks their hashes.
# Weights are data, not code: qedact's own Rattle code runs them.
set -euo pipefail
cd "$(dirname "$0")/.."

fetch() { # model folder, repository, revision, file, sha256
    local dir=models/$1 url="https://huggingface.co/$2/resolve/$3/$4"
    mkdir -p "$dir"
    if ! echo "$5  $dir/$4" | sha256sum -c --status 2>/dev/null; then
        echo "fetching $2 $4"
        curl -fsSL --retry 3 -o "$dir/$4.part" "$url"
        mv "$dir/$4.part" "$dir/$4"
        echo "$5  $dir/$4" | sha256sum -c --quiet
    fi
}

D=d1a3e8f13f8c3566299d95fcfc9a8d2382a9affc
fetch dslim-bert-base-ner dslim/bert-base-NER $D config.json a5dc77a0d60dadf5645103017f3c7b8ece4ef1b450bc1ea68e17da1d3ae7e515
fetch dslim-bert-base-ner dslim/bert-base-NER $D vocab.txt eeaa9875b23b04b4c54ef759d03db9d1ba1554838f8fb26c5d96fa551df93d02
fetch dslim-bert-base-ner dslim/bert-base-NER $D model.safetensors b04492186cfb45a64908487a17a9f8d6ddec3a403ef39db5bca688f0fa702a34

# The Stanford model's safetensors come from a later revision, which converted the weights.
S=661b9c1c717d3165512d440abc3700c386aefab6
W=eca27720223180335105d76c6b6e0587ac5f103b
fetch stanford-deidentifier-base StanfordAIMI/stanford-deidentifier-base $S config.json e28091d60d4e75673b4f4b2bbe3363cdcccbace87da48f04b6c5b669957764cc
fetch stanford-deidentifier-base StanfordAIMI/stanford-deidentifier-base $S vocab.txt 79489a52be45e6fa033521e8ce8e4f62aedc0a742ee2aa6fc04667e5b0b1454d
fetch stanford-deidentifier-base StanfordAIMI/stanford-deidentifier-base $W model.safetensors 48126d3a1138f7e8fb6cb5cacd79cbd0e49398af60829685533e664a8732bb0c
echo "models are in models/"
