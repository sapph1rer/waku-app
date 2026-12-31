#!/usr/bin/env bash
# Builds waku-server for a Linux server, inside WSL (Ubuntu 24.04). The result is server/target/linux/waku-server.
set -euo pipefail
cd "$(dirname "$0")/.."
# Kept on the Linux disk: far faster there than on drive C.
CARGO_TARGET_DIR=~/waku-target ~/.cargo/bin/cargo build --release --locked
mkdir -p target/linux
cp ~/waku-target/release/waku-server target/linux/waku-server
