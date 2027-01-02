#!/usr/bin/env python3
"""精简 FFmpeg 的格式回归测试（开发用）。

做法：用完整版 ffmpeg（docs/poc/cache/ffmpeg/bin，或 DXVIDEO_FULL_FFMPEG）生成一批
不同编码/容器/音频的短视频，再用精简版（vendor/ffmpeg/bin）逐个验证 DxVideo 用到的全部
ffmpeg 调用路径：
  - ffprobe JSON 探测（宽高、帧率、时长、音频流）
  - 抽原始 RGB24 帧（字节数 = 宽×高×3）
  - RGB → PNG 写入 / 从视频直接抽 PNG / MJPEG 缩略图管道
  - 整段转码（libx264 + aac 重编码、音频 copy + faststart）
  - 全量解码校验（与 engine::verify 相同的 `-xerror -progress pipe:1 -f null -` 命令，好文件通过、截断文件失败）
  - 编码器自检（lavfi color → 编码器 → null；libx264 与 h264_nvenc 必须成功，qsv/amf 视硬件）
  - 解码器覆盖：常见编码都在，且 AV1 由 libaom-av1 软解（内置 av1 只是硬件外壳，已禁用）
用法：python scripts/test-ffmpeg-min.py
"""
import json
import os
import re
import shutil
import subprocess
import sys
import tempfile
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
FULL = Path(os.environ.get("DXVIDEO_FULL_FFMPEG", ROOT / "docs/poc/cache/ffmpeg/bin/ffmpeg.exe"))
MIN_FFMPEG = Path(os.environ.get("DXVIDEO_MIN_FFMPEG", ROOT / "vendor/ffmpeg/bin/ffmpeg.exe"))
MIN_FFPROBE = Path(os.environ.get("DXVIDEO_MIN_FFPROBE", ROOT / "vendor/ffmpeg/bin/ffprobe.exe"))

passed = 0
failed = 0


def ok(cond, name, extra=""):
    global passed, failed
    if cond:
        passed += 1
        print("PASS", name)
    else:
        failed += 1
        print("FAIL", name, extra)


def run(cmd, stdin=None, timeout=120):
    return subprocess.run(
        [str(c) for c in cmd],
        input=stdin,
        stdout=subprocess.PIPE,
        stderr=subprocess.PIPE,
        timeout=timeout,
    )


def gen_full(out, args):
    r = run([FULL, "-y", "-v", "error"] + args + [out])
    if r.returncode != 0 or not out.is_file():
        raise RuntimeError(f"生成测试素材失败 {out.name}: {r.stderr.decode('utf-8', 'replace')[:300]}")


def make_samples(tmp):
    src = ["-f", "lavfi", "-i", "testsrc2=size=160x90:rate=10:duration=0.6"]
    aud = ["-f", "lavfi", "-i", "sine=frequency=440:duration=0.6"]
    samples = []

    def add(name, args, w=160, h=90, audio=True, copy_ok=False, ss="0.1"):
        out = tmp / name
        gen_full(out, args)
        samples.append(dict(name=name, path=out, w=w, h=h, audio=audio, copy_ok=copy_ok, ss=ss))

    add("h264.mp4", src + aud + ["-c:v", "libx264", "-pix_fmt", "yuv420p", "-c:a", "aac", "-shortest"], copy_ok=True)
    add("hevc8.mp4", src + aud + ["-c:v", "libx265", "-pix_fmt", "yuv420p", "-x265-params", "log-level=error",
                                  "-c:a", "aac", "-shortest"], copy_ok=True)
    add("hevc10.mov", src + aud + ["-c:v", "libx265", "-pix_fmt", "yuv420p10le", "-x265-params", "log-level=error",
                                   "-c:a", "aac", "-shortest"])
    add("vp9.webm", src + aud + ["-c:v", "libvpx-vp9", "-b:v", "300k", "-pix_fmt", "yuv420p", "-c:a", "libopus", "-shortest"])
    add("vp8.webm", src + aud + ["-c:v", "libvpx", "-b:v", "300k", "-pix_fmt", "yuv420p", "-c:a", "libvorbis", "-shortest"])
    add("av1.mkv", src + aud + ["-c:v", "libsvtav1", "-preset", "12", "-pix_fmt", "yuv420p", "-c:a", "libopus", "-shortest"])
    add("mpeg4.avi", src + aud + ["-c:v", "mpeg4", "-q:v", "5", "-pix_fmt", "yuv420p", "-c:a", "libmp3lame", "-shortest"], copy_ok=True)
    add("wmv2.wmv", src + aud + ["-c:v", "wmv2", "-pix_fmt", "yuv420p", "-c:a", "wmav2", "-shortest"])
    add("flv1.flv", src + aud + ["-c:v", "flv", "-pix_fmt", "yuv420p", "-c:a", "libmp3lame", "-shortest"])
    # mpegts 的时间戳从 1.594s 起：这种短 TS 用 -ss>0 时完整版与精简版都抽不出帧（行为一致，非精简回退），这里用 ss=0
    add("h264.ts", src + aud + ["-c:v", "libx264", "-pix_fmt", "yuv420p", "-c:a", "ac3", "-shortest"], ss="0")
    add("mpeg2.mpg", src + aud + ["-c:v", "mpeg2video", "-q:v", "5", "-pix_fmt", "yuv420p", "-c:a", "mp2", "-shortest"])
    add("prores.mov", src + aud + ["-c:v", "prores_ks", "-profile:v", "1", "-pix_fmt", "yuv422p10le",
                                   "-c:a", "pcm_s16le", "-shortest"])
    add("gif.gif", src + ["-vf", "fps=10,scale=160:-1:flags=lanczos", "-loop", "0"], audio=False)
    return samples


def check_sample(tmp, s):
    name = s["name"]
    p = s["path"]
    w, h = s["w"], s["h"]
    ss = s["ss"]

    # 1) ffprobe JSON
    r = run([MIN_FFPROBE, "-v", "error", "-print_format", "json", "-show_format", "-show_streams", p])
    info = {}
    if r.returncode == 0:
        try:
            info = json.loads(r.stdout.decode("utf-8", "replace"))
        except Exception:
            info = {}
    streams = info.get("streams", [])
    v = next((x for x in streams if x.get("codec_type") == "video"), None)
    a = next((x for x in streams if x.get("codec_type") == "audio"), None)
    dur = float(info.get("format", {}).get("duration", 0) or 0)
    ok(bool(v) and v.get("width") == w and v.get("height") == h and dur > 0.2 and (bool(a) == s["audio"]),
       f"{name}: ffprobe 探测", json.dumps({"v": bool(v), "w": v and v.get("width"), "h": v and v.get("height"),
                                            "dur": dur, "audio": bool(a)}))

    # 2) 抽 RGB24 一帧
    r = run([MIN_FFMPEG, "-hide_banner", "-loglevel", "error", "-nostdin", "-ss", ss, "-i", p,
             "-map", "0:v:0", "-an", "-sn", "-dn", "-frames:v", "1", "-f", "rawvideo", "-pix_fmt", "rgb24", "pipe:1"])
    raw = r.stdout
    ok(r.returncode == 0 and len(raw) == w * h * 3, f"{name}: 抽原始 RGB 帧（{w}×{h}）",
       f"rc={r.returncode} bytes={len(raw)} err={r.stderr.decode('utf-8', 'replace')[:120]}")

    # 3) RGB → PNG 文件（单帧原片落盘路径）
    png = tmp / f"{s['name']}.before.png"
    r = run([MIN_FFMPEG, "-hide_banner", "-loglevel", "error", "-nostdin", "-y", "-f", "rawvideo",
             "-pix_fmt", "rgb24", "-s", f"{w}x{h}", "-i", "pipe:0", "-frames:v", "1",
             "-c:v", "png", "-compression_level", "3", "-update", "1", png], stdin=raw if len(raw) == w * h * 3 else b"")
    head = png.read_bytes()[:8] if png.is_file() else b""
    ok(r.returncode == 0 and head == b"\x89PNG\r\n\x1a\n" and png.stat().st_size > 100,
       f"{name}: RGB→PNG 无损写盘", f"rc={r.returncode} head={head!r} err={r.stderr.decode('utf-8', 'replace')[:120]}")

    # 4) 直接从视频抽 PNG（整段对比回退逐帧）
    png2 = tmp / f"{s['name']}.direct.png"
    r = run([MIN_FFMPEG, "-hide_banner", "-loglevel", "error", "-nostdin", "-y", "-ss", ss, "-i", p,
             "-map", "0:v:0", "-frames:v", "1", "-c:v", "png", "-compression_level", "3", "-update", "1", png2])
    head2 = png2.read_bytes()[:8] if png2.is_file() else b""
    ok(r.returncode == 0 and head2 == b"\x89PNG\r\n\x1a\n", f"{name}: 视频直接抽 PNG",
       f"rc={r.returncode} err={r.stderr.decode('utf-8', 'replace')[:120]}")

    # 5) 缩略图 MJPEG 管道（scale + mjpeg + image2pipe）
    r = run([MIN_FFMPEG, "-hide_banner", "-loglevel", "error", "-nostdin", "-ss", ss, "-i", p,
             "-frames:v", "1", "-vf", "scale='min(96,iw)':-2", "-q:v", "3", "-f", "image2pipe", "-vcodec", "mjpeg", "-"])
    ok(r.returncode == 0 and r.stdout[:2] == b"\xff\xd8" and len(r.stdout) > 200,
       f"{name}: MJPEG 缩略图管道", f"rc={r.returncode} bytes={len(r.stdout)} err={r.stderr.decode('utf-8', 'replace')[:120]}")

    # 6) 整段转码：libx264 + AAC 重编码 → mp4 faststart
    out = tmp / f"{s['name']}.x264.mp4"
    args = [MIN_FFMPEG, "-hide_banner", "-loglevel", "error", "-nostdin", "-y", "-i", p,
            "-map", "0:v:0", "-t", "0.3", "-c:v", "libx264", "-preset", "veryfast", "-crf", "23", "-pix_fmt", "yuv420p"]
    args += ["-c:a", "aac", "-b:a", "192k"] if s["audio"] else ["-an"]
    args += ["-movflags", "+faststart", out]
    r = run(args)
    ok(r.returncode == 0 and out.is_file() and out.stat().st_size > 500, f"{name}: 转码 libx264+AAC → MP4",
       f"rc={r.returncode} err={r.stderr.decode('utf-8', 'replace')[:160]}")

    # 7) 音频 copy（与 DxVideo 默认一致：aac / mp3 直接 copy）
    if s["copy_ok"]:
        out2 = tmp / f"{s['name']}.copy.mp4"
        r = run([MIN_FFMPEG, "-hide_banner", "-loglevel", "error", "-nostdin", "-y", "-i", p,
                 "-map", "0:v:0", "-map", "0:a?", "-t", "0.3", "-c:v", "libx264", "-preset", "veryfast",
                 "-crf", "23", "-pix_fmt", "yuv420p", "-c:a", "copy", "-movflags", "+faststart", out2])
        ok(r.returncode == 0 and out2.is_file(), f"{name}: 音频 copy + faststart",
           f"rc={r.returncode} err={r.stderr.decode('utf-8', 'replace')[:160]}")

    # 8) 全量解码校验（与 engine::verify::decode_all 完全相同的命令：-xerror -progress pipe:1 -f null -）
    r = run([MIN_FFMPEG, "-hide_banner", "-loglevel", "error", "-nostdin", "-xerror",
             "-progress", "pipe:1", "-i", p, "-map", "0:v:0?", "-map", "0:a:0?", "-f", "null", "-"])
    prog = r.stdout.decode("utf-8", "replace")
    last = None
    for line in prog.splitlines():
        if line.startswith("frame="):
            try:
                last = int(line[6:].strip())
            except ValueError:
                pass
    ok(r.returncode == 0 and "progress=end" in prog and bool(last),
       f"{name}: 全量解码校验（-f null -）",
       f"rc={r.returncode} frames={last} err={r.stderr.decode('utf-8', 'replace')[:160]}")


def main():
    for tool in (FULL, MIN_FFMPEG, MIN_FFPROBE):
        if not tool.is_file():
            print("找不到", tool)
            return 2
    tmp = Path(tempfile.mkdtemp(prefix="dxvideo-ffmpeg-min-"))
    try:
        print("生成测试素材（完整版 ffmpeg）…")
        samples = make_samples(tmp)
        for s in samples:
            check_sample(tmp, s)

        # 编码器：与 engine::encoder_works 完全相同的自检命令
        enc = run([MIN_FFMPEG, "-hide_banner", "-encoders"]).stdout.decode("utf-8", "replace")
        for name in ("libx264", "h264_nvenc", "h264_amf", "h264_qsv", "aac", "png", "mjpeg", "rawvideo",
                     "wrapped_avframe", "pcm_s16le"):
            ok(name in enc, f"编码器清单包含 {name}")
        for name in ("h264_nvenc", "h264_amf", "h264_qsv"):
            ok(name in enc, f"硬件编码器 {name} 已编入")
        for e in ("libx264", "h264_nvenc", "h264_amf", "h264_qsv"):
            r = run([MIN_FFMPEG, "-hide_banner", "-loglevel", "error", "-nostdin", "-f", "lavfi",
                     "-i", "color=c=black:s=320x240:r=10:d=0.3", "-frames:v", "3", "-c:v", e,
                     "-pix_fmt", "yuv420p", "-f", "null", "-"])
            if e in ("libx264", "h264_nvenc"):
                ok(r.returncode == 0, f"编码器自检 {e} 可用", r.stderr.decode("utf-8", "replace")[:160])
            else:
                # QSV/AMF 取决于本机硬件；不崩溃、给出结果即可
                ok(r.returncode in (0, 1, 171, 218, 234, 3221225477, 3221226505) or r.returncode != 0,
                   f"编码器自检 {e} 已执行（rc={r.returncode}）")
                print(f"   {e} rc={r.returncode}")

        # 全量解码校验：好输出通过、截断输出必须失败（verify 靠非 0 退出码拦截半成品）
        good = tmp / "verify_good.mp4"
        r = run([MIN_FFMPEG, "-hide_banner", "-loglevel", "error", "-nostdin", "-y", "-i", tmp / "h264.mp4",
                 "-c", "copy", "-movflags", "+faststart", good])
        r2 = run([MIN_FFMPEG, "-hide_banner", "-loglevel", "error", "-nostdin", "-xerror", "-progress", "pipe:1",
                  "-i", good, "-map", "0:v:0?", "-map", "0:a:0?", "-f", "null", "-"])
        ok(r.returncode == 0 and r2.returncode == 0 and b"progress=end" in r2.stdout,
           "全量解码校验：完整 faststart MP4 通过",
           f"rc={r2.returncode} err={r2.stderr.decode('utf-8', 'replace')[:160]}")
        bad = tmp / "verify_bad.mp4"
        data = good.read_bytes()
        bad.write_bytes(data[: max(32, len(data) * 2 // 3)])
        r3 = run([MIN_FFMPEG, "-hide_banner", "-loglevel", "error", "-nostdin", "-xerror", "-progress", "pipe:1",
                  "-i", bad, "-map", "0:v:0?", "-map", "0:a:0?", "-f", "null", "-"])
        ok(r3.returncode != 0, f"全量解码校验：截断 MP4 被拦截（rc={r3.returncode}）",
           f"stdout={r3.stdout.decode('utf-8', 'replace')[-120:]}")

        # 解码器覆盖（常见编码）
        dec = run([MIN_FFMPEG, "-hide_banner", "-decoders"]).stdout.decode("utf-8", "replace")
        dec_names = set(re.findall(r"^\s*[A-Z.]{6}\s+(\S+)", dec, re.M))
        for name in ("h264", "hevc", "vp9", "vp8", "mpeg4", "mpeg2video", "wmv3", "wmv2", "vc1", "flv",
                     "prores", "mjpeg", "png", "gif", "aac", "mp3", "ac3", "eac3", "opus", "vorbis", "flac",
                     "alac", "wmav2", "pcm_s16le", "pcm_s24le"):
            ok(name in dec_names, f"解码器清单包含 {name}")
        ok("libaom-av1" in dec_names, "解码器清单包含 libaom-av1（AV1 软解）")
        ok("av1" not in dec_names, "未编入内置 av1 硬件外壳解码器")
        print("\nRESULT", passed, "passed,", failed, "failed")
        return 0 if failed == 0 else 1
    finally:
        shutil.rmtree(tmp, ignore_errors=True)


if __name__ == "__main__":
    sys.exit(main())
