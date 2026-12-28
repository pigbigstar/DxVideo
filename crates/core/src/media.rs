use serde::{Deserialize, Serialize};

/// 从 ffprobe 归一化后的媒体信息。时间单位均为秒。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct MediaInfo {
    pub path: String,
    pub width: u32,
    pub height: u32,
    pub fps: f64,
    pub duration_secs: f64,
    pub video_codec: String,
    #[serde(default)]
    pub pix_fmt: Option<String>,
    #[serde(default)]
    pub video_bitrate_bps: Option<u64>,
    /// 容器里记录的帧数；缺失时由时长×帧率估算。
    #[serde(default)]
    pub nb_frames: Option<u64>,
    #[serde(default)]
    pub has_audio: bool,
    #[serde(default)]
    pub audio_codec: Option<String>,
    #[serde(default)]
    pub container: Option<String>,
    #[serde(default)]
    pub size_bytes: Option<u64>,
}

impl MediaInfo {
    /// 输入视频的估计帧数；优先用容器元数据。
    pub fn expected_input_frames(&self) -> u64 {
        if let Some(n) = self.nb_frames.filter(|n| *n > 0) {
            return n;
        }
        (self.duration_secs * self.fps).round().max(1.0) as u64
    }

    pub fn duration_text(&self) -> String {
        let total = self.duration_secs.max(0.0).round() as u64;
        let (h, m, s) = (total / 3600, (total % 3600) / 60, total % 60);
        if h > 0 {
            format!("{h} 小时 {m} 分 {s} 秒")
        } else if m > 0 {
            format!("{m} 分 {s} 秒")
        } else {
            format!("{s} 秒")
        }
    }

    pub fn resolution_text(&self) -> String {
        let tier = if self.height >= 2160 {
            "4K"
        } else if self.height >= 1440 {
            "2K"
        } else if self.height >= 1080 {
            "1080p"
        } else if self.height >= 720 {
            "720p"
        } else {
            "标清"
        };
        format!("{}×{}", self.width, self.height) + if tier == "标清" { "" } else { "" }
    }

    /// 界面摘要：“2 分 13 秒 · 1920×1080 · 30 帧”
    pub fn summary_zh(&self) -> String {
        format!(
            "{} · {}×{} · {} 帧",
            self.duration_text(),
            self.width,
            self.height,
            self.fps.round() as u32
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> MediaInfo {
        MediaInfo {
            path: "a.mp4".into(),
            width: 1280,
            height: 720,
            fps: 30.0,
            duration_secs: 133.0,
            video_codec: "h264".into(),
            pix_fmt: None,
            video_bitrate_bps: None,
            nb_frames: None,
            has_audio: false,
            audio_codec: None,
            container: None,
            size_bytes: None,
        }
    }

    #[test]
    fn summary_matches_design_copy() {
        let m = sample();
        assert_eq!(m.summary_zh(), "2 分 13 秒 · 1280×720 · 30 帧");
    }

    #[test]
    fn frames_fallback_to_duration_times_fps() {
        assert_eq!(sample().expected_input_frames(), 3990);
        let mut m = sample();
        m.nb_frames = Some(90);
        assert_eq!(m.expected_input_frames(), 90);
    }
}
