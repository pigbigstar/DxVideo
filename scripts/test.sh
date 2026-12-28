#!/usr/bin/env bash
# 跑工作区全部单测（不依赖 GPU/模型文件）。
set -euo pipefail
cd "$(dirname "$0")/.."
W64="${W64DEVKIT_BIN:-/d/tools/w64devkit/w64devkit/bin}"
export PATH="$W64:$HOME/.cargo/bin:$PATH"
exec cargo test --workspace "$@"
