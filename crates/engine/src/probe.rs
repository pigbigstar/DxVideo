use std::path::Path;
use std::process::{Command, Stdio};

use dxvideo_core::MediaInfo;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::error::{EngineError, EngineResult};

/// 探测详情：媒体信息 + 视频/音频/容器时长（输出校验用）。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct MediaDetail {
    #[serde(flatten)]
    pub media: MediaInfo,
    /// 视频流时长（秒）。
    #[serde(default)]
    pub video_duration_secs: Option<f64>,
    /// 音频流时长（秒）；无音轨时为 None。
    #[serde(default)]
    pub audio_duration_secs: Option<f64>,
    /// 容器总时长（秒）。
    #[serde(default)]
    pub format_duration_secs: Option<f64>,
}

/// 用 ffprobe 读取媒体信息。ffprobe 缺失、退出码非 0 或 JSON 不合法都归为 Probe/Unsupported。
pub fn probe(ffprobe: &Path, input: &Path) -> EngineResult<MediaInfo> {
    Ok(probe_detail(ffprobe, input)?.media)
}

/// 同 [`probe`]，额外返回视频/音频/容器时长。
pub fn probe_detail(ffprobe: &Path, input: &Path) -> EngineResult<MediaDetail> {
    if !input.is_file() {
        return Err(EngineError::InputNotFound(input.display().to_string()));
    }
    let mut cmd = Command::new(ffprobe);
    cmd.args([
        "-v",
        "error",
        "-print_format",
        "json",
        "-show_format",
        "-show_streams",
    ])
    .arg(input)
    .stdin(Stdio::null())
    .stdout(Stdio::piped())
    .stderr(Stdio::piped());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    let out = cmd.output().map_err(|e| {
        EngineError::Probe(format!("无法启动 ffprobe（{}）：{e}", ffprobe.display()))
    })?;
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr);
        return Err(EngineError::Probe(format!(
            "ffprobe 退出码 {}：{}",
            out.status.code().unwrap_or(-1),
            err.trim()
        )));
    }
    let text = String::from_utf8_lossy(&out.stdout);
    parse_ffprobe_detail(&text, &input.to_string_lossy())
}

/// 纯函数解析 ffprobe JSON，便于用固定样本做单测。
pub fn parse_ffprobe_json(raw: &str, path: &str) -> EngineResult<MediaInfo> {
    Ok(parse_ffprobe_detail(raw, path)?.media)
}

/// 解析 ffprobe JSON 为 [`MediaDetail`]（媒体信息 + 各条流时长）。
pub fn parse_ffprobe_detail(raw: &str, path: &str) -> EngineResult<MediaDetail> {
    let v: Value =
        serde_json::from_str(raw).map_err(|e| EngineError::Probe(format!("JSON 解析失败：{e}")))?;
    let streams = v
        .get("streams")
        .and_then(Value::as_array)
        .ok_or_else(|| EngineError::Probe("ffprobe 输出缺少 streams".into()))?;
    let is_attached_pic = |s: &Value| -> bool {
        s.get("disposition")
            .and_then(|d| d.get("attached_pic"))
            .and_then(Value::as_i64)
            .unwrap_or(0)
            == 1
    };
    let video = streams
        .iter()
        .find(|s| {
            s.get("codec_type").and_then(Value::as_str) == Some("video") && !is_attached_pic(s)
        })
        .ok_or_else(|| EngineError::Unsupported("文件里没有视频画面".into()))?;

    let width = video
        .get("width")
        .and_then(Value::as_u64)
        .filter(|w| *w > 0)
        .ok_or_else(|| EngineError::Probe("视频流缺少 width".into()))? as u32;
    let height = video
        .get("height")
        .and_then(Value::as_u64)
        .filter(|h| *h > 0)
        .ok_or_else(|| EngineError::Probe("视频流缺少 height".into()))? as u32;

    // 手机竖拍：旋转 90/270 度时显示宽高互换（ffmpeg 解码默认自动旋转）
    let rotation = video
        .get("tags")
        .and_then(|t| t.get("rotate"))
        .and_then(Value::as_str)
        .and_then(|s| s.parse::<f64>().ok())
        .or_else(|| {
            video
                .get("side_data_list")
                .and_then(Value::as_array)
                .and_then(|arr| {
                    arr.iter()
                        .find_map(|d| d.get("rotation").and_then(Value::as_f64))
                })
        })
        .unwrap_or(0.0);
    let (width, height) = if (rotation.round() as i64).abs() % 180 == 90 {
        (height, width)
    } else {
        (width, height)
    };

    let fps = video
        .get("avg_frame_rate")
        .and_then(Value::as_str)
        .and_then(parse_rate)
        .or_else(|| {
            video
                .get("r_frame_rate")
                .and_then(Value::as_str)
                .and_then(parse_rate)
        })
        .ok_or_else(|| EngineError::Probe("无法读取帧率".into()))?;
    if !(fps > 0.0 && fps < 1000.0) {
        return Err(EngineError::Probe(format!("帧率异常：{fps}")));
    }

    let format = v.get("format");
    let duration_secs = video
        .get("duration")
        .and_then(Value::as_str)
        .and_then(|s| s.parse::<f64>().ok())
        .filter(|d| *d > 0.0)
        .or_else(|| {
            format
                .and_then(|f| f.get("duration"))
                .and_then(Value::as_str)
                .and_then(|s| s.parse::<f64>().ok())
        })
        .ok_or_else(|| EngineError::Probe("无法读取时长".into()))?;
    if duration_secs.is_nan() || duration_secs <= 0.0 {
        return Err(EngineError::Probe("视频时长为 0".into()));
    }

    let nb_frames = video
        .get("nb_frames")
        .and_then(Value::as_str)
        .and_then(|s| s.parse::<u64>().ok())
        .filter(|n| *n > 0);

    let video_bitrate_bps = video
        .get("bit_rate")
        .and_then(Value::as_str)
        .and_then(|s| s.parse::<u64>().ok())
        .filter(|b| *b > 0)
        .or_else(|| {
            format
                .and_then(|f| f.get("bit_rate"))
                .and_then(Value::as_str)
                .and_then(|s| s.parse::<u64>().ok())
                .filter(|b| *b > 0)
        });

    let video_duration_secs = video
        .get("duration")
        .and_then(Value::as_str)
        .and_then(|s| s.parse::<f64>().ok())
        .filter(|d| d.is_finite() && *d > 0.0);
    let format_duration_secs = format
        .and_then(|f| f.get("duration"))
        .and_then(Value::as_str)
        .and_then(|s| s.parse::<f64>().ok())
        .filter(|d| d.is_finite() && *d > 0.0);
    let audio = streams
        .iter()
        .find(|s| s.get("codec_type").and_then(Value::as_str) == Some("audio"));
    let audio_duration_secs = audio.and_then(|a| {
        a.get("duration")
            .and_then(Value::as_str)
            .and_then(|s| s.parse::<f64>().ok())
            .filter(|d| d.is_finite() && *d > 0.0)
            .or_else(|| {
                // 部分容器（如 MKV）只在音频流 tags.DURATION 里写时长（HH:MM:SS.mmm）
                a.get("tags")
                    .and_then(|t| t.get("DURATION"))
                    .and_then(Value::as_str)
                    .and_then(parse_hms_duration)
            })
            // 再不行用容器时长兜底（单音轨视频里两者通常一致）
            .or(format_duration_secs)
    });

    let media = MediaInfo {
        path: path.to_string(),
        width,
        height,
        fps,
        duration_secs,
        video_codec: video
            .get("codec_name")
            .and_then(Value::as_str)
            .unwrap_or("unknown")
            .to_string(),
        pix_fmt: video
            .get("pix_fmt")
            .and_then(Value::as_str)
            .map(str::to_string),
        video_bitrate_bps,
        nb_frames,
        has_audio: audio.is_some(),
        audio_codec: audio
            .and_then(|a| a.get("codec_name"))
            .and_then(Value::as_str)
            .map(str::to_string),
        container: format
            .and_then(|f| f.get("format_name"))
            .and_then(Value::as_str)
            .map(str::to_string),
        size_bytes: format
            .and_then(|f| f.get("size"))
            .and_then(Value::as_str)
            .and_then(|s| s.parse::<u64>().ok()),
    };
    Ok(MediaDetail {
        media,
        video_duration_secs,
        audio_duration_secs,
        format_duration_secs,
    })
}

/// 解析 "HH:MM:SS.mmm"（或 "MM:SS.mmm"）为秒。
fn parse_hms_duration(s: &str) -> Option<f64> {
    let parts: Vec<&str> = s.trim().split(':').collect();
    if parts.is_empty() || parts.len() > 3 {
        return None;
    }
    let mut total = 0.0;
    for p in parts {
        let v: f64 = p.trim().parse().ok()?;
        if !v.is_finite() || v < 0.0 {
            return None;
        }
        total = total * 60.0 + v;
    }
    (total > 0.0).then_some(total)
}

/// 解析 "30000/1001" 之类的帧率分数。
fn parse_rate(s: &str) -> Option<f64> {
    let (a, b) = s.split_once('/')?;
    let (n, d): (f64, f64) = (a.trim().parse().ok()?, b.trim().parse().ok()?);
    if d == 0.0 || n <= 0.0 {
        return None;
    }
    Some(n / d)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = r#"{
      "streams": [
        {"codec_type":"video","codec_name":"h264","width":1280,"height":720,"pix_fmt":"yuv420p",
         "avg_frame_rate":"30/1","r_frame_rate":"30/1","duration":"3.000000","nb_frames":"90",
         "bit_rate":"3733901","disposition":{"attached_pic":0}},
        {"codec_type":"audio","codec_name":"aac","channels":2}
      ],
      "format": {"format_name":"mov,mp4,m4a,3gp,3g2,mj2","duration":"3.000000","size":"1402128","bit_rate":"3739008"}
    }"#;

    #[test]
    fn parses_sample_and_audio() {
        let m = parse_ffprobe_json(SAMPLE, "a.mp4").unwrap();
        assert_eq!((m.width, m.height), (1280, 720));
        assert!((m.fps - 30.0).abs() < 1e-9);
        assert_eq!(m.duration_secs, 3.0);
        assert_eq!(m.nb_frames, Some(90));
        assert_eq!(m.video_bitrate_bps, Some(3_733_901));
        assert!(m.has_audio);
        assert_eq!(m.audio_codec.as_deref(), Some("aac"));
        assert_eq!(m.video_codec, "h264");
        assert_eq!(m.size_bytes, Some(1_402_128));
    }

    #[test]
    fn parses_ntsc_fraction() {
        assert!((parse_rate("30000/1001").unwrap() - 29.97002997).abs() < 1e-6);
        assert_eq!(parse_rate("0/0"), None);
        assert_eq!(parse_rate("25"), None);
    }

    #[test]
    fn rotation_swaps_display_dimensions() {
        let raw = r#"{"streams":[
          {"codec_type":"video","width":1920,"height":1080,"avg_frame_rate":"60/1","duration":"5.0",
           "side_data_list":[{"rotation":-90}],"disposition":{"attached_pic":0}}
        ],"format":{"format_name":"mp4","duration":"5.0"}}"#;
        let m = parse_ffprobe_json(raw, "phone.mp4").unwrap();
        assert_eq!((m.width, m.height), (1080, 1920));
        assert!(!m.has_audio);
        assert_eq!(m.video_bitrate_bps, None);
        assert_eq!(m.container.as_deref(), Some("mp4"));
    }

    #[test]
    fn attached_pic_is_not_the_video_stream() {
        let raw = r#"{"streams":[
          {"codec_type":"video","codec_name":"mjpeg","width":500,"height":500,"avg_frame_rate":"25/1",
           "disposition":{"attached_pic":1}},
          {"codec_type":"video","codec_name":"hevc","width":3840,"height":2160,"avg_frame_rate":"24/1",
           "duration":"10.0","disposition":{"attached_pic":0}}
        ],"format":{"format_name":"mov","duration":"10.0"}}"#;
        let m = parse_ffprobe_json(raw, "movie.mov").unwrap();
        assert_eq!((m.width, m.height), (3840, 2160));
        assert_eq!(m.video_codec, "hevc");
    }

    #[test]
    fn video_without_stream_is_unsupported() {
        let raw = r#"{"streams":[{"codec_type":"audio","codec_name":"aac"}],"format":{"duration":"3.0"}}"#;
        assert!(matches!(
            parse_ffprobe_json(raw, "audio.m4a"),
            Err(EngineError::Unsupported(_))
        ));
    }

    #[test]
    fn invalid_json_is_probe_error() {
        assert!(matches!(
            parse_ffprobe_json("not json", "x"),
            Err(EngineError::Probe(_))
        ));
        assert!(matches!(
            parse_ffprobe_json("{}", "x"),
            Err(EngineError::Probe(_))
        ));
    }

    #[test]
    fn detail_reports_stream_durations() {
        let d = parse_ffprobe_detail(SAMPLE, "a.mp4").unwrap();
        assert_eq!(d.media.width, 1280);
        assert_eq!(d.video_duration_secs, Some(3.0));
        assert!((d.audio_duration_secs.unwrap() - 3.0).abs() < 1e-9);
        assert_eq!(d.format_duration_secs, Some(3.0));

        // MKV 风格：音频流没有 duration，回退 tags.DURATION
        let raw = r#"{"streams":[
          {"codec_type":"video","width":640,"height":360,"avg_frame_rate":"24/1","duration":"2.5","codec_name":"h264"},
          {"codec_type":"audio","codec_name":"aac","tags":{"DURATION":"00:00:02.480000000"}}
        ],"format":{"format_name":"matroska","duration":"2.520"}}"#;
        let d = parse_ffprobe_detail(raw, "b.mkv").unwrap();
        assert!((d.audio_duration_secs.unwrap() - 2.48).abs() < 1e-9);
        assert_eq!(parse_hms_duration("01:02:03.5"), Some(3723.5));
        assert_eq!(parse_hms_duration("bad"), None);
    }
}
