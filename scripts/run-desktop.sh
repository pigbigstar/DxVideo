#!/usr/bin/env bash
# 本地开发方式启动桌面应用（可带参数：视频路径）。
# 正式使用直接双击 apps/desktop/target/release/DxVideo.exe 即可：
#   数据目录 %LOCALAPPDATA%\DxVideo（models / runtime / settings.json / tasks.json）。
# 这个脚本只是方便开发：没配置模型/运行库时指向仓库内已有的缓存与构建产物。
set -euo pipefail
cd "$(dirname "$0")/.."
ROOT="$(pwd -W 2>/dev/null || pwd)"
EXE="$ROOT/apps/desktop/target/release/DxVideo.exe"
if [ ! -f "$EXE" ]; then
  echo "还没构建桌面应用：先运行 bash scripts/build-desktop.sh" >&2
  exit 1
fi

ENVS=()
if [ -z "$(printenv DXVIDEO_WORKER || true)" ] && [ -f "$ROOT/target/release/dxvideo-worker.exe" ]; then
  ENVS+=("DXVIDEO_WORKER=$ROOT/target/release/dxvideo-worker.exe")
fi
if [ -z "$(printenv DXVIDEO_MODELS_DIR || true)" ] && [ -d "$ROOT/docs/poc/cache" ]; then
  ENVS+=("DXVIDEO_MODELS_DIR=$ROOT/docs/poc/cache")
fi
if [ -z "$(printenv DXVIDEO_ORT_DLL || true)" ] && [ -f "$ROOT/docs/poc/cache/ort-runtime/onnxruntime.dll" ]; then
  ENVS+=("DXVIDEO_ORT_DLL=$ROOT/docs/poc/cache/ort-runtime/onnxruntime.dll")
fi
if [ -z "$(printenv DXVIDEO_FFMPEG || true)" ] && [ -f "$ROOT/docs/poc/cache/ffmpeg/bin/ffmpeg.exe" ]; then
  ENVS+=("DXVIDEO_FFMPEG=$ROOT/docs/poc/cache/ffmpeg/bin/ffmpeg.exe")
fi
if [ -z "$(printenv DXVIDEO_FFPROBE || true)" ] && [ -f "$ROOT/docs/poc/cache/ffmpeg/bin/ffprobe.exe" ]; then
  ENVS+=("DXVIDEO_FFPROBE=$ROOT/docs/poc/cache/ffmpeg/bin/ffprobe.exe")
fi

exec env "${ENVS[@]}" "$EXE" "$@"
