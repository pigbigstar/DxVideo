#!/usr/bin/env bash
# 构建整个工作区（默认 release）。本机无 MSVC，使用 GNU 工具链 + 便携 w64devkit。
set -euo pipefail
cd "$(dirname "$0")/.."
W64="${W64DEVKIT_BIN:-/d/tools/w64devkit/w64devkit/bin}"
export PATH="$W64:$HOME/.cargo/bin:$PATH"
exec cargo build --workspace --release "$@"
