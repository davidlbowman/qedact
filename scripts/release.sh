#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."

version=${1:?usage: scripts/release.sh VERSION}
out=dist/release/$version
model=models/multilingual-bert-ner-compact

stop() {
    echo "release: $1" >&2
    exit 1
}

[[ $version =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]] || stop "$version isn't a version like 0.2.0"
[[ ! -e $out ]] || stop "$out is already there; move it away to pack this version again"
[[ -z $(git status --porcelain) ]] || stop "commit first: a release is made from a commit"
for file in deploy/Dockerfile deploy/helm/qedact/Chart.yaml core/telemetry/BUILD.bazel; do
    grep -qF "$version" "$file" || stop "$file has another version than $version"
done
(cd "$model" && sha256sum -c --quiet --strict) <deploy/model/SHA256SUMS || stop "$model isn't the measured model"

./scripts/release-notes.sh "$version" >/dev/null

./scripts/build-image.sh
mkdir -p dist/release
packing=$(mktemp -d dist/release/packing.XXXXXX)
chmod 0755 "$packing"
mkdir "$packing/model"
tar --sort=name --owner=0 --group=0 --numeric-owner --mtime="@$(git log -1 --format=%ct)" --transform 's,^\(.*/\)*,qedact/,' \
    -c dist/qedact dist/playground apps/qedact/qedact.toml LICENSE NOTICE dist/THIRD_PARTY_LICENSES | gzip -n9 >"$packing/qedact-linux-x86_64.tar.gz"
docker tag qedact "qedact:$version"
docker save qedact:latest "qedact:$version" | gzip -n9 >"$packing/qedact-image-linux-x86_64.tar.gz"
(cd "$packing" && sha256sum -- *.tar.gz >SHA256SUMS)
cp "$model"/{config.json,model.safetensors,vocab.txt} deploy/model/{LICENSE,README.md,SHA256SUMS} "$packing/model/"
git rev-parse HEAD >"$packing/commit"

mv "$packing" "$out"

echo "ready in $out, nothing uploaded:"
(cd "$out" && find . -type f ! -name commit -printf '%s %P\n' | sort -k2 | numfmt --to=iec --field=1)
echo "make publish-release VERSION=$version puts these on GitHub"
