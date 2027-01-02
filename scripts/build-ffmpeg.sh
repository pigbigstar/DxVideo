#!/usr/bin/env bash
# 自建精简 FFmpeg（DxVideo 内置）：只保留 DxVideo 用到的能力，体积从官方 full 构建的
# 两个 exe 共 ~322MB 降到 ~22MB（ffmpeg.exe 用 --enable-small -Os 约 17.3MB；
# ffprobe.exe 只留 demuxer/parser/少量解码器做探测，约 5.2MB）。产物：vendor/ffmpeg/bin/{ffmpeg.exe,ffprobe.exe}
# （scripts/package.sh 默认使用；开发布局可用 FFMPEG/FFPROBE 环境变量指向它跑 e2e）。
#
# 保留的能力（与 DxVideo 的调用点一一对应）：
#   - 全部内置解码器 + 全部 demuxer（任意常见输入都能打开）
#     （硬件解码器 av1_qsv/h264_amf… 不编入：hwaccel 全关、拆帧在 CPU 做，避免被自动选中而报错；
#      FFmpeg 内置的 av1 解码器只是硬件加速外壳、纯软解不可用，所以禁用它并接入 libaom 做 AV1 软解）
#   - 编码器：libx264（CPU 回退）、h264_nvenc / h264_qsv / h264_amf（显卡编码）、
#             aac（音频转码）、png / mjpeg / rawvideo（单帧对比与缩略图）、
#             wrapped_avframe / pcm_s16le（null 复用器：成品全量解码校验 `-f null -`）
#   - 复用器：mp4 / mov / rawvideo / image2 / image2pipe / null
#   - 协议：file / pipe / fd（FFmpeg 8 里命令行的 `-` 会映射到 fd: 协议，编码器 stdin 输入要用）；
#           输入设备：lavfi（编码器自检用的 color 源）
#   - 滤镜：scale / pad / format / color / aresample / aformat / null / anull（及自动带入的少量）
# 去掉的是其余外部编码库（x265 / svtav1 / rav1e / vvenc / vpx / xvid / webp …）、
# 网络、字幕渲染、蓝光/DVD、SDL/Vulkan/OpenCL、ffplay 等；libaom 只编解码器、不编编码器。
#
# 版本全部固定（URL + SHA256）。需要：w64devkit（gcc/make/pkg-config/cmake，路径可用
# DXVIDEO_W64DEVKIT 覆盖，默认 /d/tools/w64devkit/w64devkit）、curl、unzip、git（只取 AMF 头文件）、
# perl（libaom 生成版本头用；Git for Windows 自带，找不到 perl 时尝试 C:/Program Files/Git/usr/bin/perl.exe，
# 也可用 DXVIDEO_PERL 指定）。
# 许可：FFmpeg 以 GPLv3 分发（因启用 libx264），x264 为 GPLv2+，libaom 为 BSD-2-Clause + AOM 专利许可；随包保留
# ffmpeg/COPYING.GPLv3.txt，并在 NOTICE / README 注明版本与源码来源。
#
# 用法：
#   bash scripts/build-ffmpeg.sh            # 缺什么建什么；已编译好则跳过 FFmpeg 编译
#   bash scripts/build-ffmpeg.sh --clean    # 清掉 src/prefix/build/bin（保留已下载的源码包）后重建
#   bash scripts/build-ffmpeg.sh --force    # 强制重新配置并编译 FFmpeg
set -euo pipefail
cd "$(dirname "$0")/.."
ROOT_WIN="$(pwd -W 2>/dev/null || pwd)"
# pwd 在部分 MSYS 启动方式下会返回 Windows 风格路径（D:/...），统一转成 POSIX 路径给 bash/configure 用
ROOT="$(cygpath -u "$ROOT_WIN" 2>/dev/null || pwd)"
DEVKIT="${DXVIDEO_W64DEVKIT:-/d/tools/w64devkit/w64devkit}"

MODE="${1:-}"
VENDOR="$ROOT/vendor/ffmpeg"
DL="$VENDOR/dl"
SRC="$VENDOR/src"
PREFIX="$VENDOR/prefix"
PREFIX_WIN="$ROOT_WIN/vendor/ffmpeg/prefix"
BIN="$VENDOR/bin"
TMP="$VENDOR/tmp"

if [ "$MODE" = "--clean" ]; then
  echo "== 清理 $VENDOR（保留 dl 里已校验的源码包）"
  rm -rf "$SRC" "$PREFIX" "$BIN" "$TMP" "$VENDOR/build"
fi
if [ "$MODE" = "--force" ]; then
  FORCE=1
else
  FORCE=0
fi

if [ ! -x "$DEVKIT/bin/gcc.exe" ] && [ ! -x "$DEVKIT/bin/gcc" ]; then
  echo "找不到 w64devkit：$DEVKIT（用 DXVIDEO_W64DEVKIT 指向它的根目录）" >&2
  exit 1
fi
mkdir -p "$DL" "$SRC" "$PREFIX/lib/pkgconfig" "$PREFIX/include" "$BIN" "$TMP" "$VENDOR/build"
export PATH="$DEVKIT/bin:$PATH"
export TMPDIR="$TMP"   # FFmpeg configure 会用 $TMPDIR/ffconf.xxx 做编译测试，必须是 MSYS 风格路径
export PKG_CONFIG_PATH="$PREFIX_WIN/lib/pkgconfig"
JOBS="${JOBS:-$(nproc 2>/dev/null || echo 4)}"

# 固定版本
FFMPEG_VER="8.1"
FFMPEG_URL="https://ffmpeg.org/releases/ffmpeg-${FFMPEG_VER}.tar.xz"
FFMPEG_SHA="b072aed6871998cce9b36e7774033105ca29e33632be5b6347f3206898e0756a"
X264_COMMIT="0480cb05fa188d37ae87e8f4fd8f1aea3711f7ee"
X264_URL="https://code.videolan.org/videolan/x264/-/archive/${X264_COMMIT}/x264-${X264_COMMIT}.tar.bz2"
X264_SHA="f05c59f2e83d494c36307025dca2d3afc6b4d185f3a3453d06cc4fecd7094057"
NV_VER="n12.2.72.0"   # 必须是 12.x：FFmpeg 8.1 的 nvenc 用 NVENC API 12（13.x 改了结构体字段名）
NV_URL="https://codeload.github.com/FFmpeg/nv-codec-headers/tar.gz/refs/tags/${NV_VER}"
NV_SHA="dbeaec433d93b850714760282f1d0992b1254fc3b5a6cb7d76fc1340a1e47563"
VPL_VER="v2.18.0"
VPL_URL="https://codeload.github.com/intel/libvpl/tar.gz/refs/tags/${VPL_VER}"
VPL_SHA="94c7cec85c81564f5d3c2f0226dfd74c72cdcc35ab881a4b143d27ec6c2028be"
ZLIB_VER="1.3.1"
ZLIB_URL="https://zlib.net/fossils/zlib-${ZLIB_VER}.tar.gz"
ZLIB_SHA="9a93b2b7dfdac77ceba5a558a580e74667dd6fede4585b91eefb60f03b72df23"
NASM_VER="2.16.03"
NASM_URL="https://www.nasm.us/pub/nasm/releasebuilds/${NASM_VER}/win64/nasm-${NASM_VER}-win64.zip"
NASM_SHA="3ee4782247bcb874378d02f7eab4e294a84d3d15f3f6ee2de2f47a46aa7226e6"
AOM_VER="3.12.0"
AOM_URL="https://storage.googleapis.com/aom-releases/libaom-${AOM_VER}.tar.gz"
AOM_SHA="d89daa160a0ea1409c4193be5b17c9591024c4f5a0e545dcb9d197535c66836e"

file_sha() { sha256sum "$1" | cut -d' ' -f1; }

fetch() { # url sha256 filename
  local url="$1" sha="$2" name="$3" out="$DL/$3"
  if [ -f "$out" ] && [ "$(file_sha "$out")" = "$sha" ]; then
    return 0
  fi
  echo "== 下载 $name"
  rm -f "$out"
  curl -fL --retry 3 --retry-delay 2 --max-time 600 -o "$out" "$url" || { echo "下载失败：$name（$url）" >&2; exit 1; }
  if [ "$(file_sha "$out")" != "$sha" ]; then
    echo "校验失败：$name（期望 $sha，实际 $(file_sha "$out")）" >&2
    exit 1
  fi
}

echo "== [1/7] 获取源码"
fetch "$NASM_URL" "$NASM_SHA" "nasm-${NASM_VER}-win64.zip"
fetch "$FFMPEG_URL" "$FFMPEG_SHA" "ffmpeg-${FFMPEG_VER}.tar.xz"
fetch "$X264_URL" "$X264_SHA" "x264-${X264_COMMIT}.tar.bz2"
fetch "$NV_URL" "$NV_SHA" "nv-codec-headers-${NV_VER}.tar.gz"
fetch "$VPL_URL" "$VPL_SHA" "libvpl-${VPL_VER}.tar.gz"
fetch "$ZLIB_URL" "$ZLIB_SHA" "zlib-${ZLIB_VER}.tar.gz"
fetch "$AOM_URL" "$AOM_SHA" "libaom-${AOM_VER}.tar.gz"

if [ ! -x "$SRC/nasm-${NASM_VER}/nasm.exe" ]; then
  unzip -q -o "$DL/nasm-${NASM_VER}-win64.zip" -d "$SRC"
fi
export PATH="$SRC/nasm-${NASM_VER}:$PATH"

# 解压（幂等：目录已存在时直接覆盖解压，不先删）
if [ ! -f "$SRC/.ffmpeg-extracted" ]; then
  tar xf "$DL/ffmpeg-${FFMPEG_VER}.tar.xz" -C "$SRC" && touch "$SRC/.ffmpeg-extracted"
fi
if [ ! -f "$SRC/.x264-extracted" ]; then
  mkdir -p "$SRC/x264" && tar xjf "$DL/x264-${X264_COMMIT}.tar.bz2" -C "$SRC/x264" --strip-components=1 && touch "$SRC/.x264-extracted"
fi
if [ ! -f "$SRC/.nv-extracted" ]; then
  mkdir -p "$SRC/nv" && tar xzf "$DL/nv-codec-headers-${NV_VER}.tar.gz" -C "$SRC/nv" --strip-components=1 && touch "$SRC/.nv-extracted"
fi
if [ ! -f "$SRC/.vpl-extracted" ]; then
  mkdir -p "$SRC/libvpl" && tar xzf "$DL/libvpl-${VPL_VER}.tar.gz" -C "$SRC/libvpl" --strip-components=1 && touch "$SRC/.vpl-extracted"
fi
if [ ! -f "$SRC/.zlib-extracted" ]; then
  tar xzf "$DL/zlib-${ZLIB_VER}.tar.gz" -C "$SRC" && touch "$SRC/.zlib-extracted"
fi
if [ ! -f "$SRC/.aom-extracted" ]; then
  mkdir -p "$SRC/aom" && tar xzf "$DL/libaom-${AOM_VER}.tar.gz" -C "$SRC/aom" --strip-components=1 && touch "$SRC/.aom-extracted"
fi
# AMF 头文件：仓库很大，只稀疏取 amf/public/include（~700KB）。AMF 头文件向前兼容，取 master 即可。
if [ ! -f "$SRC/AMF-repo/amf/public/include/core/Version.h" ]; then
  echo "== 获取 AMF 头文件（稀疏克隆）"
  if [ ! -d "$SRC/AMF-repo/.git" ]; then
    git clone -q --depth 1 --filter=blob:none --sparse https://github.com/GPUOpen-LibrariesAndSDKs/AMF.git "$SRC/AMF-repo"
  fi
  (cd "$SRC/AMF-repo" && git sparse-checkout set amf/public/include >/dev/null 2>&1)
fi
echo "   AMF 头文件 commit：$(cd "$SRC/AMF-repo" && git rev-parse --short HEAD 2>/dev/null || echo unknown)"

echo "== [2/7] 依赖：zlib（PNG 编码）"
if [ ! -f "$PREFIX/lib/libz.a" ]; then
  (cd "$SRC/zlib-${ZLIB_VER}" && make -f win32/Makefile.gcc PREFIX=x86_64-w64-mingw32- libz.a >/dev/null)
  cp -f "$SRC/zlib-${ZLIB_VER}/libz.a" "$PREFIX/lib/"
  cp -f "$SRC/zlib-${ZLIB_VER}/zlib.h" "$SRC/zlib-${ZLIB_VER}/zconf.h" "$PREFIX/include/"
fi

echo "== [3/7] 依赖：libx264（CPU 回退编码）"
if [ ! -f "$PREFIX/lib/libx264.a" ]; then
  (cd "$SRC/x264" && ./configure \
      --prefix="$PREFIX_WIN" --host=x86_64-w64-mingw32 \
      --enable-static --disable-cli --disable-opencl --disable-swscale \
      --disable-lavf --disable-ffms --disable-gpac --disable-interlaced \
      --disable-avs --disable-vapoursynth --bit-depth=8 >/dev/null \
    && make -j"$JOBS" >/dev/null && make install >/dev/null)
fi

echo "== [4/7] 依赖：nv-codec-headers（NVENC）+ AMF 头文件 + libvpl（QSV）"
mkdir -p "$PREFIX/include"
cp -rf "$SRC/nv/include/ffnvcodec" "$PREFIX/include/"
sed "s#@@PREFIX@@#${PREFIX_WIN}#g" "$SRC/nv/ffnvcodec.pc.in" > "$PREFIX/lib/pkgconfig/ffnvcodec.pc"
mkdir -p "$PREFIX/include/AMF"
cp -r "$SRC/AMF-repo/amf/public/include/." "$PREFIX/include/AMF/"
if [ ! -f "$PREFIX/lib/libvpl.a" ]; then
  cmake -S "$SRC/libvpl" -B "$VENDOR/build/libvpl" -G "Unix Makefiles" \
    -DCMAKE_BUILD_TYPE=Release -DBUILD_SHARED_LIBS=OFF -DBUILD_TESTS=OFF \
    -DINSTALL_EXAMPLES=OFF -DCMAKE_INSTALL_PREFIX="$PREFIX_WIN" \
    -DCMAKE_C_COMPILER=gcc -DCMAKE_CXX_COMPILER=g++ >/dev/null
  cmake --build "$VENDOR/build/libvpl" -j"$JOBS" >/dev/null
  cmake --install "$VENDOR/build/libvpl" >/dev/null
fi

echo "== [5/7] 依赖：libaom（AV1 软件解码，仅解码器）"
if [ ! -f "$PREFIX/lib/libaom.a" ]; then
  PERL_BIN="${DXVIDEO_PERL:-}"
  if [ -z "$PERL_BIN" ]; then
    PERL_BIN="$(command -v perl 2>/dev/null || true)"
  fi
  if [ -z "$PERL_BIN" ] && [ -x "/c/Program Files/Git/usr/bin/perl.exe" ]; then
    PERL_BIN="/c/Program Files/Git/usr/bin/perl.exe"
  fi
  if [ -z "$PERL_BIN" ]; then
    echo "找不到 perl（libaom 生成版本头需要）；可用 DXVIDEO_PERL 指定" >&2
    exit 1
  fi
  echo "   perl: $PERL_BIN"
  cmake -S "$SRC/aom" -B "$VENDOR/build/aom" -G "Unix Makefiles" \
    -DCMAKE_BUILD_TYPE=Release -DCMAKE_INSTALL_PREFIX="$PREFIX_WIN" \
    -DCMAKE_C_COMPILER=gcc -DCMAKE_CXX_COMPILER=g++ -DPERL_EXECUTABLE="$(cygpath -m "$PERL_BIN")" \
    -DENABLE_DOCS=0 -DENABLE_TESTS=0 -DENABLE_TOOLS=0 -DENABLE_EXAMPLES=0 -DENABLE_CCACHE=0 \
    -DCONFIG_AV1_ENCODER=0 -DCONFIG_AV1_DECODER=1 -DCONFIG_PIC=1 \
    -DCONFIG_LIBYUV=0 -DCONFIG_WEBM_IO=0 -DAOM_TARGET_CPU=x86_64 -DCONFIG_RUNTIME_CPU_DETECT=1 \
    > "$VENDOR/build/aom-cmake.log" 2>&1 || { tail -20 "$VENDOR/build/aom-cmake.log" >&2; exit 1; }
  cmake --build "$VENDOR/build/aom" -j"$JOBS" > "$VENDOR/build/aom-make.log" 2>&1 || { tail -20 "$VENDOR/build/aom-make.log" >&2; exit 1; }
  cmake --install "$VENDOR/build/aom" >/dev/null
fi

echo "== [6/7] 配置并编译 FFmpeg ${FFMPEG_VER}"
if [ "$FORCE" = "0" ] && [ -x "$BIN/ffmpeg.exe" ]; then
  echo "   已有 $BIN/ffmpeg.exe，跳过编译（要重编加 --force）"
else
  cd "$SRC/ffmpeg-${FFMPEG_VER}"
  echo "   nasm: $(command -v nasm || echo 未找到)（$(nasm -v 2>&1 | head -1)）"
  ./configure \
    --prefix="$PREFIX_WIN" \
    --arch=x86_64 --target-os=mingw32 --cc=gcc --cxx=g++ --ar=gcc-ar --ranlib=gcc-ranlib --nm=gcc-nm \
    --pkg-config=pkg-config --pkg-config-flags="--static" \
    --extra-cflags="-I$PREFIX_WIN/include -Os" \
    --extra-ldflags="-L$PREFIX_WIN/lib -static -static-libgcc" \
    --extra-libs="-lstdc++ -lpthread" \
    --enable-gpl --enable-version3 \
    --disable-debug --disable-doc --disable-ffplay --disable-ffprobe \
    --disable-network --disable-iconv \
    --disable-autodetect --enable-zlib --enable-small \
    --enable-ffnvcodec --enable-nvenc --enable-amf --enable-libvpl \
    --enable-libx264 --enable-libaom \
    --disable-encoders --disable-hwaccels --disable-outdevs \
    --disable-decoder=av1 \
    --disable-decoder=av1_qsv \
    --disable-decoder=av1_amf \
    --disable-decoder=h264_qsv \
    --disable-decoder=h264_amf \
    --disable-decoder=hevc_qsv \
    --disable-decoder=hevc_amf \
    --disable-decoder=mjpeg_qsv \
    --disable-decoder=mpeg2_qsv \
    --disable-decoder=vc1_qsv \
    --disable-decoder=vp8_qsv \
    --disable-decoder=vp9_amf \
    --disable-decoder=vp9_qsv \
    --disable-decoder=vvc_qsv \
    --disable-filters --disable-protocols --disable-muxers --disable-indevs \
    --enable-encoder=libx264 --enable-encoder=h264_nvenc --enable-encoder=h264_amf --enable-encoder=h264_qsv \
    --enable-encoder=aac --enable-encoder=png --enable-encoder=mjpeg --enable-encoder=rawvideo \
    --enable-encoder=wrapped_avframe --enable-encoder=pcm_s16le \
    --enable-muxer=mp4 --enable-muxer=mov --enable-muxer=rawvideo --enable-muxer=image2 \
    --enable-muxer=image2pipe --enable-muxer=null \
    --enable-protocol=file --enable-protocol=pipe --enable-protocol=fd \
    --enable-indev=lavfi \
    --enable-filter=scale --enable-filter=pad --enable-filter=format --enable-filter=color \
    --enable-filter=aresample --enable-filter=aformat --enable-filter=null --enable-filter=anull \
    > "$VENDOR/build/configure.log" 2>&1 || { tail -20 "$VENDOR/build/configure.log" >&2; exit 1; }
  for item in CONFIG_LIBX264 CONFIG_LIBAOM CONFIG_LIBAOM_AV1_DECODER CONFIG_H264_NVENC_ENCODER CONFIG_H264_AMF_ENCODER CONFIG_H264_QSV_ENCODER CONFIG_AAC_ENCODER CONFIG_PNG_ENCODER CONFIG_WRAPPED_AVFRAME_ENCODER CONFIG_PCM_S16LE_ENCODER CONFIG_LAVFI_INDEV CONFIG_FD_PROTOCOL; do
    if ! grep -q "^${item}=yes" ffbuild/config.mak; then
      echo "配置缺少 $item（见 $VENDOR/build/configure.log）" >&2
      exit 1
    fi
  done
  make -j"$JOBS" > "$VENDOR/build/make.log" 2>&1 || { tail -30 "$VENDOR/build/make.log" >&2; exit 1; }
  cp -f ffmpeg.exe "$BIN/"
  strip -s "$BIN/ffmpeg.exe"
  cd "$ROOT"
fi

# 极简 ffprobe：DxVideo 只用它读媒体信息（宽高/帧率/时长/音轨），不需要完整解码器。
# 用独立的新解压源码目录配置：--disable-everything --enable-demuxers --enable-parsers，
# 外加少量容器头里拿不到宽高时必须开解码器才能读出尺寸的老编码（flv1/h263/msmpeg4/rv*）。
PROBE_SRC="$SRC/ffmpeg-probe"
if [ "$FORCE" = "0" ] && [ -x "$BIN/ffprobe.exe" ] && [ -f "$VENDOR/build/probe.stamp" ]; then
  echo "   已有 $BIN/ffprobe.exe，跳过编译（要重编加 --force）"
else
  if [ ! -f "$PROBE_SRC/.extracted" ]; then
    echo "== 准备极简 ffprobe 源码目录（$PROBE_SRC）"
    rm -rf "$PROBE_SRC"
    mkdir -p "$PROBE_SRC"
    tar xf "$DL/ffmpeg-${FFMPEG_VER}.tar.xz" -C "$PROBE_SRC" --strip-components=1
    touch "$PROBE_SRC/.extracted"
  fi
  cd "$PROBE_SRC"
  ./configure \
    --prefix="$PREFIX_WIN" \
    --arch=x86_64 --target-os=mingw32 --cc=gcc --cxx=g++ --ar=gcc-ar --ranlib=gcc-ranlib --nm=gcc-nm \
    --pkg-config=pkg-config --pkg-config-flags="--static" \
    --extra-cflags="-I$PREFIX_WIN/include -O2" \
    --extra-ldflags="-L$PREFIX_WIN/lib -static -static-libgcc" \
    --extra-libs="-lstdc++ -lpthread" \
    --disable-debug --disable-doc --disable-network --disable-iconv --disable-autodetect --enable-zlib \
    --disable-everything --enable-demuxers --enable-parsers \
    --enable-protocol=file --enable-protocol=pipe --enable-protocol=fd \
    --disable-ffmpeg --disable-ffplay --enable-ffprobe \
    --enable-decoder=flv,h263,h263p,msmpeg4v2,msmpeg4v3,rv10,rv20,rv30,rv40 \
    > "$VENDOR/build/probe-configure.log" 2>&1 || { tail -20 "$VENDOR/build/probe-configure.log" >&2; exit 1; }
  make -j"$JOBS" ffprobe.exe > "$VENDOR/build/probe-make.log" 2>&1 || { tail -30 "$VENDOR/build/probe-make.log" >&2; exit 1; }
  strip -s ffprobe.exe
  cp -f ffprobe.exe "$BIN/ffprobe.exe"
  touch "$VENDOR/build/probe.stamp"
  cd "$ROOT"
fi

echo "== [7/7] 产物"
ls -la "$BIN/ffmpeg.exe" "$BIN/ffprobe.exe"
"$BIN/ffmpeg.exe" -hide_banner -version | head -2
echo "OK：精简 FFmpeg 已就绪（$BIN）"
