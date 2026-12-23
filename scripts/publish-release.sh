#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."

version=${1:?usage: scripts/publish-release.sh VERSION}
out=dist/release/$version
model_sha256=$(awk '$2 == "model.safetensors" { print $1 }' deploy/model/SHA256SUMS)
model_tag=model-${model_sha256:0:12}

stop() {
    echo "publish-release: $1" >&2
    exit 1
}

changes=$(./scripts/release-notes.sh "$version")
[[ -s $out/commit ]] || stop "run make release VERSION=$version first"
commit=$(cat "$out/commit")
git fetch -q origin main
git merge-base --is-ancestor "$commit" origin/main || stop "push $commit first"
(cd "$out" && sha256sum -c --quiet SHA256SUMS && cd model && sha256sum -c --quiet SHA256SUMS)

if gh release view "$model_tag" >/dev/null 2>&1; then
    echo "$model_tag is already published"
else
    gh release create "$model_tag" "$out"/model/* --target "$commit" --latest=false \
        --title "Language model ${model_sha256:0:12}" --notes-file deploy/model/README.md
fi
gh release create "v$version" "$out"/*.tar.gz "$out/SHA256SUMS" --target "$commit" --latest --title "QEDact $version" --notes-file - <<NOTES
$changes

## Try it

Run QEDact without building anything:

\`\`\`sh
git clone https://github.com/davidlbowman/qedact
cd qedact
make download
make demo
\`\`\`

- **qedact-linux-x86_64.tar.gz:** the service, the playground and the default policy.
- **qedact-image-linux-x86_64.tar.gz:** the Docker image, for \`docker load\`.
- **The language model** is [a release of its own](https://github.com/davidlbowman/qedact/releases/tag/$model_tag), under the Academic Free License 3.0. Without it, most names and places are missed.

These need Linux on an x86-64 processor with AVX2, which is most made since 2013. They were built from $commit. How much it misses is in [the README](https://github.com/davidlbowman/qedact#how-well-it-works).
NOTES
