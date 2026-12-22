#!/usr/bin/env bash
# Install into an empty prefix. Fail closed if a rolling package was replaced.
set -euo pipefail
: "${VITASDK:?Set VITASDK to an empty absolute path}"
[[ $VITASDK = /* ]] && [[ ! -e $VITASDK ]] || { echo "Expected a new absolute VITASDK path" >&2; exit 1; }
manifest=$(realpath "$(dirname "$0")/packages.sha256")
temp=$(mktemp -d)
trap 'rm -r "$temp"' EXIT
cd "$temp"
url=https://github.com/vitasdk/autobuilds/releases/download/master-linux-v2.540/vitasdk-x86_64-linux-gnu-2026-05-24_12-05-02.tar.bz2
curl -fsSL --retry 3 "$url" -o sdk.tar.bz2
echo 'b1a8f4d6e41460c9ecf2c3c4590eb7eb3ea6b690767f508bd5696dbc77a4272e  sdk.tar.bz2' | sha256sum --check
while read -r hash file; do
    curl -fsSL --retry 3 "https://github.com/vitasdk/packages/releases/download/master/$file" -o "$file"
done < "$manifest"
sha256sum --check --strict "$manifest"
mkdir -p "$VITASDK"
tar xjf sdk.tar.bz2 --strip-components=1 -C "$VITASDK"
while read -r hash file; do
    tar xf "$file" -C "$VITASDK/arm-vita-eabi"
done < "$manifest"
