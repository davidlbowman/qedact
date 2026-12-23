#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."

releases=${QEDACT_RELEASES:-https://github.com/davidlbowman/qedact/releases}
out=dist/download
model=models/multilingual-bert-ner-compact
model_sha256=$(awk '$2 == "model.safetensors" { print $1 }' deploy/model/SHA256SUMS)

fetch() {
    local from=$1 file=$2 to=$3
    echo "downloading $file"
    curl -fL --progress-bar --retry 3 -o "$to" "$from/$file"
}

if [[ $(uname -sm) != "Linux x86_64" ]] || ! grep -qw avx2 /proc/cpuinfo; then
    echo "download: the binaries need Linux on an x86-64 processor with AVX2" >&2
    exit 1
fi

mkdir -p "$out" "$model"
for file in SHA256SUMS qedact-linux-x86_64.tar.gz qedact-image-linux-x86_64.tar.gz; do
    fetch "$releases/latest/download" "$file" "$out/$file"
done
(cd "$out" && sha256sum -c --quiet SHA256SUMS)
tar -xzf "$out/qedact-linux-x86_64.tar.gz" -C "$out" --strip-components=1
if docker info >/dev/null 2>&1; then
    docker load -q -i "$out/qedact-image-linux-x86_64.tar.gz"
else
    echo "Docker isn't running, so the image wasn't loaded; make demo works without it"
fi

while read -r sha256 file; do
    if ! echo "$sha256  $model/$file" | sha256sum -c --status 2>/dev/null; then
        fetch "$releases/download/model-${model_sha256:0:12}" "$file" "$model/$file.part"
        echo "$sha256  $model/$file.part" | sha256sum -c --quiet
        mv "$model/$file.part" "$model/$file"
    fi
done <deploy/model/SHA256SUMS
echo "the binaries are in $out and the model is in $model; its license is deploy/model/LICENSE"
