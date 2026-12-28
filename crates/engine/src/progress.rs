use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Stage {
    Preparing,
    Upscaling,
    Interpolating,
    UpscalingAndInterpolating,
    Finalizing,
    Done,
}

impl Stage {
    pub fn label_zh(self) -> &'static str {
        match self {
            Stage::Preparing => "准备中",
            Stage::Upscaling => "正在让画面更清楚",
            Stage::Interpolating => "正在让动作更流畅",
            Stage::UpscalingAndInterpolating => "正在让画面又清楚又流畅",
            Stage::Finalizing => "正在收尾",
            Stage::Done => "完成",
        }
    }
}

/// 推给界面/CLI 的进度快照。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Progress {
    pub stage: Stage,
    /// 0..=1；未完成前最高 0.985，Done 时为 1。
    pub fraction: f32,
    /// 已处理的输入帧 / 计划处理的输入帧。
    pub input_frames_done: u64,
    pub input_frames_total: u64,
    /// 已写出的输出帧 / 估计输出总帧数（补帧时为输入帧数 × 2）。
    pub output_frames_done: u64,
    pub output_frames_total_est: u64,
    pub elapsed_secs: f64,
    pub eta_secs: Option<f64>,
    /// 输出帧吞吐（帧/秒）。
    pub output_fps: f64,
    pub message: String,
    pub worker_restarts: u32,
    pub scene_cuts: u64,
}

impl Progress {
    pub fn fraction_percent(&self) -> f32 {
        (self.fraction * 100.0).clamp(0.0, 100.0)
    }

    pub fn eta_text(&self) -> String {
        match self.eta_secs {
            Some(s) if s.is_finite() && s >= 0.0 => {
                let s = s.round() as u64;
                if s >= 3600 {
                    format!("{} 小时 {} 分", s / 3600, (s % 3600) / 60)
                } else if s >= 60 {
                    format!("{} 分 {} 秒", s / 60, s % 60)
                } else {
                    format!("{s} 秒")
                }
            }
            _ => "计算中".into(),
        }
    }
}
