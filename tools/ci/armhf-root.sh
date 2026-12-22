#!/usr/bin/env bash
# Ubuntu 24.04. Download armhf libraries without replacing host packages.
set -euo pipefail
: "${DSVITA_SYSROOT:?Select an empty armhf sysroot}"
[[ $DSVITA_SYSROOT = /* && ! -e $DSVITA_SYSROOT ]] || exit 1
temp=$(mktemp -d)
trap 'rm -r "$temp"' EXIT
cd "$temp"
mkdir -p lists/partial archives/partial
echo 'deb [arch=armhf signed-by=/usr/share/keyrings/ubuntu-archive-keyring.gpg] https://ports.ubuntu.com/ubuntu-ports noble main universe' > armhf.list
echo 'deb [arch=armhf signed-by=/usr/share/keyrings/ubuntu-archive-keyring.gpg] https://ports.ubuntu.com/ubuntu-ports noble-updates main universe' >> armhf.list
apt=(apt-get -o APT::Architecture=armhf -o APT::Architectures::=armhf
     -o Dir::Etc::sourcelist="$temp/armhf.list" -o Dir::Etc::sourceparts=-
     -o Dir::State::lists="$temp/lists" -o Dir::State::status=/dev/null
     -o Dir::Cache::archives="$temp/archives" -o Acquire::Retries=3)
"${apt[@]}" update
"${apt[@]}" --download-only --no-install-recommends --yes install \
    libsdl2-2.0-0 libgl1 libglx-mesa0 libgl1-mesa-dri
"${apt[@]}" download libc6-dev libgcc-13-dev libstdc++-13-dev linux-libc-dev libsdl2-dev \
    libgl-dev libglx-dev libegl-dev libgles-dev libdrm-dev libgbm-dev libwayland-dev \
    libx11-dev libxau-dev libxext-dev libxfixes-dev libxkbcommon-dev libxrandr-dev libxrender-dev x11proto-dev
mkdir -p "$DSVITA_SYSROOT"
ln -s usr/lib "$DSVITA_SYSROOT/lib"
for package in ./*.deb archives/*_armhf.deb; do
    dpkg-deb -x "$package" "$DSVITA_SYSROOT"
done
test -e "$DSVITA_SYSROOT/lib/ld-linux-armhf.so.3"
