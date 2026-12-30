//! 视频编码器选择：默认优先用显卡编码（NVENC / QSV / AMF），不可用时回退 libx264（CPU）。
//!
//! 推理侧（超分 / 补帧）本身固定走 DirectML 显卡；这里负责把编码这一步也默认交给显卡，
//! 避免整条链路只有编码在吃 CPU。

use std::path::Path;
use std::process::{Command, Stdio};

pub const ENCODER_AUTO: &str = "auto";
pub const ENCODER_LIBX264: &str = "libx264";
/// 自动模式下的尝试顺序（NVIDIA → Intel → AMD）。
pub const HW_ENCODERS: [&str; 3] = ["h264_nvenc", "h264_qsv", "h264_amf"];
pub const KNOWN_ENCODERS: [&str; 5] = ["auto", "h264_nvenc", "h264_qsv", "h264_amf", "libx264"];

/// 把用户/预设里的别名归一成内部值。
pub fn normalize_requested(requested: &str) -> String {
    match requested.trim().to_ascii_lowercase().as_str() {
        "" | "auto" | "gpu" => ENCODER_AUTO.into(),
        "nvenc" | "h264_nvenc" | "nvidia" => "h264_nvenc".into(),
        "qsv" | "h264_qsv" | "intel" => "h264_qsv".into(),
        "amf" | "h264_amf" | "amd" => "h264_amf".into(),
        "x264" | "cpu" | "libx264" => ENCODER_LIBX264.into(),
        other => other.to_string(),
    }
}

/// 用 3 帧 320×240 的测试画面确认某个硬件编码器在本机真的可用（NVENC 要求最小尺寸 ≥ 145）
/// （编码器存在、显卡与驱动正常）。libx264 直接视为可用。
pub fn encoder_works(ffmpeg: &Path, enc: &str) -> bool {
    if enc == ENCODER_LIBX264 {
        return true;
    }
    let mut cmd = Command::new(ffmpeg);
    cmd.args([
        "-hide_banner",
        "-loglevel",
        "error",
        "-nostdin",
        "-f",
        "lavfi",
        "-i",
        "color=c=black:s=320x240:r=10:d=0.3",
        "-frames:v",
        "3",
        "-c:v",
        enc,
        "-pix_fmt",
        "yuv420p",
        "-f",
        "null",
        "-",
    ])
    .stdin(Stdio::null())
    .stdout(Stdio::null())
    .stderr(Stdio::null());
    no_window(&mut cmd);
    let status = cmd.status();
    matches!(status, Ok(s) if s.success())
}

fn no_window(cmd: &mut Command) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    #[cfg(not(windows))]
    let _ = cmd;
}

/// 解析最终要用的编码器名：`auto` → 第一台可用的显卡编码器，否则 libx264；
/// 显式指定但本机跑不起来时也回退 libx264，保证任务能完成。
pub fn resolve_video_encoder(ffmpeg: &Path, requested: &str) -> String {
    let req = normalize_requested(requested);
    if req != ENCODER_AUTO {
        if req == ENCODER_LIBX264 || encoder_works(ffmpeg, &req) {
            return req;
        }
        return ENCODER_LIBX264.into();
    }
    for enc in HW_ENCODERS {
        if encoder_works(ffmpeg, enc) {
            return enc.into();
        }
    }
    ENCODER_LIBX264.into()
}

/// 给界面展示的编码器中文说明。
pub fn encoder_display_zh(enc: &str) -> &'static str {
    match enc {
        "h264_nvenc" => "显卡编码（NVIDIA NVENC）",
        "h264_qsv" => "显卡编码（Intel 快速同步）",
        "h264_amf" => "显卡编码（AMD AMF）",
        "libx264" => "CPU 编码（x264）",
        _ => "自动选择编码器",
    }
}

/// 把通用质量档映射成 NVENC 的 p1..p7（p1 最快，p7 最慢最精细）。
pub fn nvenc_preset(encoder_preset: &str) -> &'static str {
    match encoder_preset {
        "ultrafast" | "superfast" => "p1",
        "veryfast" => "p3",
        "faster" | "fast" => "p4",
        "medium" => "p5",
        "slow" | "slower" | "veryslow" => "p7",
        _ => "p4",
    }
}

/// 通用速度档映射到 AMF 的 quality 档。
pub fn amf_quality(encoder_preset: &str) -> &'static str {
    match encoder_preset {
        "ultrafast" | "superfast" | "veryfast" => "speed",
        "faster" | "fast" | "medium" => "balanced",
        _ => "quality",
    }
}

/// 通用速度档映射到 QSV 的 preset。
pub fn qsv_preset(encoder_preset: &str) -> &'static str {
    match encoder_preset {
        "ultrafast" | "superfast" | "veryfast" => "veryfast",
        "faster" | "fast" => "faster",
        "medium" => "medium",
        "slow" => "slow",
        "slower" | "veryslow" => "veryslow",
        _ => "medium",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_aliases() {
        assert_eq!(normalize_requested("auto"), "auto");
        assert_eq!(normalize_requested("gpu"), "auto");
        assert_eq!(normalize_requested("nvenc"), "h264_nvenc");
        assert_eq!(normalize_requested("NVENC"), "h264_nvenc");
        assert_eq!(normalize_requested("x264"), "libx264");
        assert_eq!(normalize_requested("cpu"), "libx264");
        assert_eq!(normalize_requested("qsv"), "h264_qsv");
        assert_eq!(normalize_requested("amf"), "h264_amf");
        assert_eq!(normalize_requested("weird"), "weird");
    }

    #[test]
    fn preset_mappings_cover_all_x264_presets() {
        for p in [
            "ultrafast",
            "superfast",
            "veryfast",
            "faster",
            "fast",
            "medium",
            "slow",
            "slower",
            "veryslow",
        ] {
            assert!(nvenc_preset(p).starts_with('p'));
            assert!(!amf_quality(p).is_empty());
            assert!(!qsv_preset(p).is_empty());
        }
    }

    #[test]
    fn libx264_always_works() {
        assert!(encoder_works(Path::new("ffmpeg"), "libx264"));
    }
}
