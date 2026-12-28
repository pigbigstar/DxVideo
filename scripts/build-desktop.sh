#!/usr/bin/env bash
# 构建桌面应用（Tauri 2，GNU 工具链）。会先出工作区的 10ve-worker.exe 并放到桌面产物旁边。
# 产物：apps/desktop/target/release/tenve-desktop.exe
set -euo pipefail
cd "$(dirname "$0")/.."
W64="${W64DEVKIT_BIN:-/d/tools/w64devkit/w64devkit/bin}"
export PATH="$W64:$HOME/.cargo/bin:$PATH"

cargo build --workspace --release
(cd apps/desktop && cargo build --release "$@")
cp -f target/release/10ve-worker.exe apps/desktop/target/release/
echo "OK: apps/desktop/target/release/tenve-desktop.exe"
