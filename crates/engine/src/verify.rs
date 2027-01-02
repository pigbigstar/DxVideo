//! 输出自动校验：分辨率、帧率、时长、音频同步、全量解码与文件完整性。
//!
//! 校验在管线写完输出、宣布成功之前执行；失败时由管线的输出守卫删除半成品并返回错误，
//! 原始素材不会被改动。

use std::path::Path;
use std::process::{Command, Stdio};
use std::time::Instant;

use serde::{Deserialize, Serialize};

use crate::error::{EngineError, EngineResult};
use crate::job::VerifyMode;
use crate::probe::{probe_detail, MediaDetail};

/// 单次输出校验的期望值（由管线根据任务与实际输出帧数算出）。
#[derive(Debug, Clone)]
pub struct VerifyExpect {
    pub width: usize,
    pub height: usize,
    pub fps: f64,
    /// 实际写出的视频帧数（解码校验要求逐帧一致）。
    pub output_frames: u64,
    /// 期望视频时长（秒）；按 output_frames / fps 计算。
    pub video_duration_secs: f64,
    /// 期望音频时长（秒）；None 表示输出不应有音轨。
    pub audio_duration_secs: Option<f64>,
    /// 是否带 max_frames 限制（时长容差放宽到几帧）。
    pub max_frames: bool,
}

/// 校验报告（写入 RunSummary / CLI JSON / 批量状态）。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct VerificationReport {
    /// `full` 或 `basic`。
    pub mode: String,
    pub passed: bool,
    pub width: usize,
    pub height: usize,
    pub fps: f64,
    pub duration_secs: f64,
    /// 容器里记录的视频帧数（可能缺失）。
    #[serde(default)]
    pub video_frames: Option<u64>,
    pub audio_expected: bool,
    pub audio_present: bool,
    #[serde(default)]
    pub audio_duration_secs: Option<f64>,
    pub audio_sync_ok: bool,
    pub full_decode_ok: bool,
    /// 全量解码得到的视频帧数（仅 full 模式）。
    #[serde(default)]
    pub decoded_frames: Option<u64>,
    pub file_size_bytes: u64,
    pub elapsed_ms: u64,
}

fn fps_tolerance(fps: f64) -> f64 {
    (fps * 0.005).max(0.05)
}

fn duration_tolerance(expected: f64, max_frames: bool, fps: f64) -> f64 {
    if max_frames {
        (3.0 / fps.max(1.0)).max(0.15)
    } else {
        (expected * 0.02).max(0.35)
    }
}

/// 校验 `output` 是否满足 `expect`；不满足返回 `EngineError::Verify`（含具体差异）。
pub fn verify_output(
    ffmpeg: &Path,
    ffprobe: &Path,
    output: &Path,
    expect: &VerifyExpect,
    mode: VerifyMode,
) -> EngineResult<VerificationReport> {
    let started = Instant::now();
    if mode == VerifyMode::Off {
        return Err(EngineError::Verify("校验模式为 off，不应调用校验".into()));
    }
    let meta = std::fs::metadata(output)
        .map_err(|e| EngineError::Verify(format!("找不到输出文件 {}：{e}", output.display())))?;
    if meta.len() == 0 {
        return Err(EngineError::Verify("输出文件是空的（0 字节）".into()));
    }
    let detail = probe_detail(ffprobe, output)
        .map_err(|e| EngineError::Verify(format!("输出文件无法读取：{e}")))?;

    let mut errs: Vec<String> = Vec::new();

    // 1) 分辨率
    let (aw, ah) = (detail.media.width as usize, detail.media.height as usize);
    if aw != expect.width || ah != expect.height {
        errs.push(format!(
            "分辨率不符：期望 {}×{}，实际 {}×{}",
            expect.width, expect.height, aw, ah
        ));
    }

    // 2) 帧率
    let fps_tol = fps_tolerance(expect.fps);
    if (detail.media.fps - expect.fps).abs() > fps_tol {
        errs.push(format!(
            "帧率不符：期望 {:.3} 帧/秒，实际 {:.3} 帧/秒",
            expect.fps, detail.media.fps
        ));
    }

    // 3) 时长（优先视频流时长）
    let actual_video_dur = detail
        .video_duration_secs
        .unwrap_or(detail.media.duration_secs);
    let dur_tol = duration_tolerance(expect.video_duration_secs, expect.max_frames, expect.fps);
    if (actual_video_dur - expect.video_duration_secs).abs() > dur_tol {
        errs.push(format!(
            "时长不符：期望 {:.3} 秒，实际 {:.3} 秒（容差 {:.3} 秒）",
            expect.video_duration_secs, actual_video_dur, dur_tol
        ));
    }

    // 4) 音频存在性与同步
    let audio_present = detail.media.has_audio;
    let mut audio_sync_ok = true;
    match expect.audio_duration_secs {
        Some(exp_audio) => {
            if !audio_present {
                errs.push("音轨丢失：输出文件里没有声音".into());
                audio_sync_ok = false;
            } else {
                let actual_audio = detail
                    .audio_duration_secs
                    .or(detail.format_duration_secs)
                    .unwrap_or(actual_video_dur);
                let a_tol = (exp_audio * 0.02).max(0.35);
                if (actual_audio - exp_audio).abs() > a_tol {
                    audio_sync_ok = false;
                    errs.push(format!(
                        "音频时长不符（音画可能不同步）：期望 {:.3} 秒，实际 {:.3} 秒",
                        exp_audio, actual_audio
                    ));
                }
                // 非 max_frames / 裁剪任务中，音轨还应与视频时长对齐
                if !expect.max_frames {
                    let v_tol = (actual_video_dur * 0.02).max(0.35);
                    if (actual_audio - actual_video_dur).abs() > v_tol {
                        audio_sync_ok = false;
                        errs.push(format!(
                            "音画不同步：视频 {:.3} 秒，音频 {:.3} 秒",
                            actual_video_dur, actual_audio
                        ));
                    }
                }
            }
        }
        None => {
            if audio_present {
                errs.push("输出文件不应包含音轨，但检测到了音频".into());
                audio_sync_ok = false;
            }
        }
    }

    // 5) 全量解码校验（full 模式）
    let mut full_decode_ok = mode != VerifyMode::Full;
    let mut decoded_frames: Option<u64> = None;
    if mode == VerifyMode::Full {
        let decode = decode_all(ffmpeg, output)?;
        decoded_frames = decode.frames;
        let mut decode_ok = true;
        match decoded_frames {
            Some(n) if n != expect.output_frames => {
                decode_ok = false;
                errs.push(format!(
                    "帧数不符：期望 {} 帧，全量解码得到 {} 帧",
                    expect.output_frames, n
                ));
            }
            None => {
                decode_ok = false;
                errs.push("全量解码没有报告视频帧数".into());
            }
            _ => {}
        }
        full_decode_ok = decode_ok;
    }

    if !errs.is_empty() {
        return Err(EngineError::Verify(format!(
            "输出校验未通过：{}",
            errs.join("；")
        )));
    }

    Ok(VerificationReport {
        mode: if mode == VerifyMode::Full {
            "full".into()
        } else {
            "basic".into()
        },
        passed: true,
        width: aw,
        height: ah,
        fps: detail.media.fps,
        duration_secs: actual_video_dur,
        video_frames: detail.media.nb_frames,
        audio_expected: expect.audio_duration_secs.is_some(),
        audio_present,
        audio_duration_secs: detail.audio_duration_secs,
        audio_sync_ok,
        full_decode_ok,
        decoded_frames,
        file_size_bytes: meta.len(),
        elapsed_ms: started.elapsed().as_millis() as u64,
    })
}

struct DecodeOutcome {
    frames: Option<u64>,
}

/// 用 ffmpeg 把输出文件的所有流完整解码一遍（null 复用器，不写文件）。
/// 退出码非 0（损坏 / 截断 / 解码错误）直接返回错误；成功则解析进度里的 `frame=N`。
fn decode_all(ffmpeg: &Path, output: &Path) -> EngineResult<DecodeOutcome> {
    let mut cmd = Command::new(ffmpeg);
    cmd.args([
        "-hide_banner",
        "-loglevel",
        "error",
        "-nostdin",
        "-xerror",
        "-progress",
        "pipe:1",
        "-i",
    ])
    .arg(output)
    .args(["-map", "0:v:0?", "-map", "0:a:0?", "-f", "null", "-"])
    .stdin(Stdio::null())
    .stdout(Stdio::piped())
    .stderr(Stdio::piped());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    let out = cmd.output().map_err(|e| {
        EngineError::Verify(format!(
            "无法启动 ffmpeg 做全量解码校验（{}）：{e}",
            ffmpeg.display()
        ))
    })?;
    if !out.status.success() {
        let stderr = String::from_utf8_lossy(&out.stderr);
        let tail = tail_lines(&stderr, 3);
        let detail = if tail.is_empty() {
            "无错误输出".to_string()
        } else {
            tail
        };
        return Err(EngineError::Verify(format!(
            "全量解码校验失败（ffmpeg 退出码 {}）：{detail}",
            out.status.code().unwrap_or(-1)
        )));
    }
    let stdout = String::from_utf8_lossy(&out.stdout);
    let frames = parse_progress_frames(&stdout);
    if !stdout.contains("progress=end") {
        // 正常解码结束时 ffmpeg 一定会输出 progress=end
        return Err(EngineError::Verify(
            "全量解码校验未正常结束（缺少完成标记）".into(),
        ));
    }
    Ok(DecodeOutcome { frames })
}

/// 从 `-progress pipe:1` 的输出里取最后一个 `frame=<N>`（视频帧数）。
pub fn parse_progress_frames(progress: &str) -> Option<u64> {
    let mut last = None;
    for line in progress.lines() {
        if let Some(v) = line.trim().strip_prefix("frame=") {
            if let Ok(n) = v.trim().parse::<u64>() {
                last = Some(n);
            }
        }
    }
    last
}

fn tail_lines(text: &str, n: usize) -> String {
    let lines: Vec<&str> = text
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .collect();
    lines[lines.len().saturating_sub(n)..].join(" | ")
}

/// 从输入探测结果里算期望音频时长（考虑 trim）。
pub fn expected_audio_secs(
    detail: &MediaDetail,
    trim_start: Option<f64>,
    trim_duration: Option<f64>,
) -> Option<f64> {
    if !detail.media.has_audio {
        return None;
    }
    let total = detail
        .audio_duration_secs
        .or(detail.format_duration_secs)
        .unwrap_or(detail.media.duration_secs);
    let start = trim_start.unwrap_or(0.0).max(0.0);
    let mut remain = (total - start).max(0.0);
    if let Some(d) = trim_duration {
        remain = remain.min(d);
    }
    Some(remain)
}

/// 确认输出文件存在、非空且 ffprobe 能读取（批量跳过已完成文件时做快速确认）。
pub fn quick_probe(ffprobe: &Path, output: &Path) -> EngineResult<MediaDetail> {
    probe_detail(ffprobe, output)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn progress_frames_uses_last_frame_line() {
        let s = "frame=1\nfps=10\nframe=24\nprogress=end\n";
        assert_eq!(parse_progress_frames(s), Some(24));
        assert_eq!(parse_progress_frames("progress=end\n"), None);
        assert_eq!(
            parse_progress_frames("frame=0\nprogress=continue\nframe=9"),
            Some(9)
        );
    }

    #[test]
    fn tolerance_rules_are_reasonable() {
        assert!(fps_tolerance(60.0) >= 0.3);
        assert!(duration_tolerance(3.0, false, 60.0) >= 0.35);
        assert!(duration_tolerance(0.25, true, 60.0) >= 0.15);
    }
}
