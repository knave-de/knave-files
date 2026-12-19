#!/usr/bin/env bash
set -euo pipefail

if (($# != 1)); then
    printf 'Usage: scripts/package-release.sh <tag>\n' >&2
    exit 2
fi

tag=$1
script_dir=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)
project_dir=$(cd -- "$script_dir/.." && pwd)
cd "$project_dir"

archive="knave-files-${tag}-linux-x86_64.tar.gz"
stage="dist/knave-files-${tag}-linux-x86_64"
service=org.freedesktop.impl.portal.desktop.knavefiles.service

rm -rf dist "$archive" SHA256SUMS.txt
mkdir -p "$stage/data/icons"

target_dir=${CARGO_TARGET_DIR:-target}
cp "$target_dir/release/knave-files" "$stage/knave-files"
chmod 755 "$stage/knave-files"
cp data/knave-files.desktop "$stage/data/knave-files.desktop"
cp data/icons/knave-files.svg "$stage/data/icons/knave-files.svg"
cp "data/$service" "$stage/data/$service"
cp data/knavefiles.portal "$stage/data/knavefiles.portal"
cp scripts/install-release.sh "$stage/install.sh"
chmod 755 "$stage/install.sh"
cp LICENSE README.md "$stage/"

tar -C dist -czf "$archive" "knave-files-${tag}-linux-x86_64"
sha256sum "$archive" > SHA256SUMS.txt
printf 'Packaged %s and SHA256SUMS.txt\n' "$archive"
