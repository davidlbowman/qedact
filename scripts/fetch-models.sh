#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."

fetch_and_verify() {
    local model_folder=$1 repository=$2 revision=$3 file=$4 sha256=$5
    local folder=models/$model_folder
    mkdir -p "$folder"
    if ! echo "$sha256  $folder/$file" | sha256sum -c --status 2>/dev/null; then
        echo "fetching $repository $file"
        curl -fsSL --retry 3 -o "$folder/$file.part" "https://huggingface.co/$repository/resolve/$revision/$file"
        mv "$folder/$file.part" "$folder/$file"
        echo "$sha256  $folder/$file" | sha256sum -c --quiet
    fi
}

dslim_revision=d1a3e8f13f8c3566299d95fcfc9a8d2382a9affc
fetch_and_verify dslim-bert-base-ner dslim/bert-base-NER $dslim_revision config.json a5dc77a0d60dadf5645103017f3c7b8ece4ef1b450bc1ea68e17da1d3ae7e515
fetch_and_verify dslim-bert-base-ner dslim/bert-base-NER $dslim_revision vocab.txt eeaa9875b23b04b4c54ef759d03db9d1ba1554838f8fb26c5d96fa551df93d02
fetch_and_verify dslim-bert-base-ner dslim/bert-base-NER $dslim_revision model.safetensors b04492186cfb45a64908487a17a9f8d6ddec3a403ef39db5bca688f0fa702a34

stanford_revision=661b9c1c717d3165512d440abc3700c386aefab6
stanford_safetensors_conversion_revision=eca27720223180335105d76c6b6e0587ac5f103b
fetch_and_verify stanford-deidentifier-base StanfordAIMI/stanford-deidentifier-base $stanford_revision config.json e28091d60d4e75673b4f4b2bbe3363cdcccbace87da48f04b6c5b669957764cc
fetch_and_verify stanford-deidentifier-base StanfordAIMI/stanford-deidentifier-base $stanford_revision vocab.txt 79489a52be45e6fa033521e8ce8e4f62aedc0a742ee2aa6fc04667e5b0b1454d
fetch_and_verify stanford-deidentifier-base StanfordAIMI/stanford-deidentifier-base $stanford_safetensors_conversion_revision model.safetensors 48126d3a1138f7e8fb6cb5cacd79cbd0e49398af60829685533e664a8732bb0c
echo "models are in models/"
