#!/usr/bin/env bash
# Ubuntu 24.04. Fail visibly on compiler upgrades so the pins can be reviewed.
set -euo pipefail
curl -fsSL --retry 3 https://apt.llvm.org/llvm-snapshot.gpg.key | sudo gpg --dearmor -o /usr/share/keyrings/dsvita-llvm.gpg
echo "deb [signed-by=/usr/share/keyrings/dsvita-llvm.gpg] https://apt.llvm.org/noble/ llvm-toolchain-noble-21 main" | sudo tee /etc/apt/sources.list.d/dsvita-llvm.list
sudo apt-get update
sudo apt-get install -y --no-install-recommends clang-21 lld-21 llvm-21 libclang-18-dev clang-format-18
clang-21 --version | grep -F 'version 21.1.8 '
clang-format-18 --version | grep -F 'version 18.1.3'
dpkg-query -W -f='${Version}' libclang-18-dev | grep -F '18.1.3'
