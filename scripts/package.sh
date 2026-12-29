#!/usr/bin/env bash
# 打绿色版（便携包）：dist/DxVideo-<版本>-win-x64/
#   DxVideo.exe（桌面应用）· dxvideo-worker.exe · dxvideo-cli.exe
#   onnxruntime.dll（DirectML.dll 用 Windows 10 1903+ 系统自带的）· models/（已验证模型，含变体）
#   ffmpeg/（内置精简 ffmpeg.exe + 极简 ffprobe.exe + 许可）
#   README.txt · NOTICE.txt
# FFmpeg 随包分发：默认用自建精简版（scripts/build-ffmpeg.sh 产出，vendor/ffmpeg/bin，GPLv3），
# 放在 exe 同目录的 ffmpeg/ 下，应用会自动优先使用。
# 可用 DXVIDEO_PACKAGE_FFMPEG 指定含 ffmpeg.exe/ffprobe.exe 的目录（如完整版 docs/poc/cache/ffmpeg/bin）。
# 需要：先能 bash scripts/build-desktop.sh；python 用于打 zip。
set -euo pipefail
cd "$(dirname "$0")/.."
ROOT="$(pwd -W 2>/dev/null || pwd)"

VERSION="$(grep -m1 '^version' apps/desktop/Cargo.toml | sed -E 's/.*"([^"]+)".*/\1/')"
DIST="$ROOT/dist/DxVideo-${VERSION}-win-x64"
ZIP="$ROOT/dist/DxVideo-${VERSION}-win-x64.zip"

MODELS_SRC="$(printenv DXVIDEO_PACKAGE_MODELS || true)"
if [ -z "$MODELS_SRC" ]; then
  for cand in "$ROOT/docs/poc/cache" "$LOCALAPPDATA/DxVideo/models"; do
    if [ -f "$cand/nomosuni2x_fp16_u8.onnx" ]; then MODELS_SRC="$cand"; break; fi
  done
fi
RUNTIME_SRC="$(printenv DXVIDEO_PACKAGE_RUNTIME || true)"
if [ -z "$RUNTIME_SRC" ]; then
  for cand in "$ROOT/docs/poc/cache/ort-runtime" "$LOCALAPPDATA/DxVideo/runtime"; do
    if [ -f "$cand/onnxruntime.dll" ]; then RUNTIME_SRC="$cand"; break; fi
  done
fi
if [ -z "$MODELS_SRC" ] || [ -z "$RUNTIME_SRC" ]; then
  echo "找不到模型或运行库（模型：$MODELS_SRC，运行库：$RUNTIME_SRC）；可用 DXVIDEO_PACKAGE_MODELS / DXVIDEO_PACKAGE_RUNTIME 指定" >&2
  exit 1
fi

echo "== 打包 DxVideo $VERSION -> $DIST"
rm -rf "$DIST" "$ZIP"
mkdir -p "$DIST/models/rife"

cp -f "$ROOT/apps/desktop/target/release/DxVideo.exe" "$DIST/DxVideo.exe"
# Tauri 的 WebView2 引导库（缺了它 exe 会直接退出，退出码 127）
cp -f "$ROOT/apps/desktop/target/release/WebView2Loader.dll" "$DIST/WebView2Loader.dll"
cp -f "$ROOT/target/release/dxvideo-worker.exe" "$DIST/dxvideo-worker.exe"
cp -f "$ROOT/target/release/dxvideo-cli.exe" "$DIST/dxvideo-cli.exe"
# 不再随包分发 DirectML.dll（9.3MB zip）：ONNX Runtime 会回退到系统自带的 C:\Windows\System32\DirectML.dll（Win10 1903+）
cp -f "$RUNTIME_SRC/onnxruntime.dll" "$DIST/"
[ -f "$RUNTIME_SRC/onnxruntime_providers_shared.dll" ] && cp -f "$RUNTIME_SRC/onnxruntime_providers_shared.dll" "$DIST/"

# 只放 catalog 里 verified 的模型（按 file 相对路径）
python - "$ROOT" "$MODELS_SRC" "$DIST" <<'PYEOF'
import json, os, shutil, sys
root, src, dist = sys.argv[1], sys.argv[2], sys.argv[3]
cat = json.load(open(os.path.join(root, 'models', 'catalog.json'), encoding='utf-8'))
missing = []
for m in cat['models']:
    if m.get('status') != 'verified':
        continue
    files = [m['file']] + [v['file'] for v in (m.get('variants') or {}).values()]
    for rel in files:
        s = os.path.join(src, rel)
        if not os.path.isfile(s):
            missing.append(rel)
            continue
        d = os.path.join(dist, 'models', rel)
        os.makedirs(os.path.dirname(d), exist_ok=True)
        shutil.copyfile(s, d)
        print('  模型', m['id'], '->', rel, os.path.getsize(d))
if missing:
    print('缺少模型文件：', missing, file=sys.stderr)
    sys.exit(1)
PYEOF

FFMPEG_SRC="$(printenv DXVIDEO_PACKAGE_FFMPEG || true)"
if [ -z "$FFMPEG_SRC" ]; then
  FFMPEG_SRC="$ROOT/vendor/ffmpeg/bin"
fi
if [ ! -f "$FFMPEG_SRC/ffmpeg.exe" ] || [ ! -f "$FFMPEG_SRC/ffprobe.exe" ]; then
  echo "找不到内置 FFmpeg（$FFMPEG_SRC 下需要 ffmpeg.exe 和 ffprobe.exe）；可用 DXVIDEO_PACKAGE_FFMPEG 指定" >&2
  exit 1
fi
mkdir -p "$DIST/ffmpeg"
cp -f "$FFMPEG_SRC/ffmpeg.exe" "$FFMPEG_SRC/ffprobe.exe" "$DIST/ffmpeg/"
cp -f "$ROOT/packaging/COPYING.GPLv3.txt" "$DIST/ffmpeg/COPYING.GPLv3.txt"

cp -f "$ROOT/packaging/README.txt" "$DIST/README.txt"
cp -f "$ROOT/NOTICE" "$DIST/NOTICE.txt"

python - "$DIST" "$ZIP" <<'PYEOF'
import os, sys, zipfile
src, out = sys.argv[1], sys.argv[2]
base = os.path.dirname(src)
with zipfile.ZipFile(out, 'w', zipfile.ZIP_DEFLATED, compresslevel=9) as z:
    for dirpath, _, files in os.walk(src):
        for f in files:
            full = os.path.join(dirpath, f)
            z.write(full, os.path.relpath(full, base))
print('OK', out, round(os.path.getsize(out) / 1024 / 1024, 1), 'MB')
PYEOF
echo "== 便携版目录：$DIST"
du -sh "$DIST" 2>/dev/null || true
