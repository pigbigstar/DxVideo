use std::path::PathBuf;

use dxvideo_core::AudioMode;
use serde::{Deserialize, Serialize};

fn default_variant_downscale() -> u32 {
    1
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct UpscaleModelConfig {
    pub id: String,
    /// 实际使用的模型文件（可能是内置降采样的变体）。
    pub path: PathBuf,
    /// 模型文件的原生放大倍率。
    pub scale: u32,
    pub tile: u32,
    pub tile_pad: u32,
    /// 模型文件已内置的降采样倍率（1 = 未内置；2 = 输出为模型倍率的 1/2）。
    #[serde(default = "default_variant_downscale")]
    pub variant_downscale: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct InterpModelConfig {
    pub id: String,
    pub path: PathBuf,
    /// 输入宽高对齐倍数（RIFE 为 64）。
    pub pad_multiple: u32,
    /// 首版只支持 2。
    pub fps_multiplier: u32,
}

/// 一次已解析好模型路径的任务。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct PipelineJob {
    pub input: PathBuf,
    pub output: PathBuf,
    pub upscale: Option<UpscaleModelConfig>,
    pub interp: Option<InterpModelConfig>,
    pub crf: u8,
    pub encoder_preset: String,
    /// 视频编码器：auto（默认优先显卡）/ h264_nvenc / h264_qsv / h264_amf / libx264。
    #[serde(default = "default_video_encoder")]
    pub video_encoder: String,
    pub audio_mode: AudioMode,
    /// 切镜阈值：相邻帧低分辨率平均绝对差 ≥ 该值时不插帧，直接复制当前帧。
    pub scene_cut_threshold: f32,
    /// 只处理前 N 个输入帧（冒烟测试/预览用）；None = 全片。
    pub max_frames: Option<u64>,
    /// 只处理从第几秒开始的一段（预览用）；None = 从头。
    #[serde(default)]
    pub trim_start: Option<f64>,
    /// 裁剪片段时长（秒，预览用）；None = 直到结尾。
    #[serde(default)]
    pub trim_duration: Option<f64>,
    /// 最终输出相对输入的目标倍率（超采样：先按模型倍率放大，再缩小到该倍率）。
    /// 必须能整除模型倍率（例如 4× 模型可设 2 或 1）；None = 与模型倍率相同。
    #[serde(default)]
    pub out_scale: Option<u32>,
}

fn default_video_encoder() -> String {
    "auto".into()
}

impl PipelineJob {
    pub fn validate(&self) -> Result<(), String> {
        let enc = crate::encoder::normalize_requested(&self.video_encoder);
        if !crate::encoder::KNOWN_ENCODERS.contains(&enc.as_str()) {
            return Err(format!("未知的视频编码器：{}", self.video_encoder));
        }
        if self.upscale.is_none() && self.interp.is_none() {
            return Err("没有选择任何增强步骤".into());
        }
        if let Some(o) = self.out_scale {
            match &self.upscale {
                None => {
                    if o != 1 {
                        return Err(format!("未选择放大模型时输出倍率只能为 1，收到 {o}"));
                    }
                }
                Some(u) => {
                    if o == 0 || o > u.scale || u.scale % o != 0 {
                        return Err(format!(
                            "输出倍率不合法：模型 {}×、目标 {}×（目标需为模型倍率的整数分之一）",
                            u.scale, o
                        ));
                    }
                }
            }
        }
        if let Some(u) = &self.upscale {
            if u.scale == 0 || u.scale > 8 {
                return Err(format!("不支持的放大倍率：{}", u.scale));
            }
            if u.tile < 32 || u.tile_pad * 2 >= u.tile {
                return Err(format!(
                    "tile 参数不合法：tile={} pad={}",
                    u.tile, u.tile_pad
                ));
            }
            if u.variant_downscale == 0
                || u.variant_downscale > u.scale
                || u.scale % u.variant_downscale != 0
            {
                return Err(format!(
                    "模型变体参数不合法：模型 {}×、变体缩小 {}×",
                    u.scale, u.variant_downscale
                ));
            }
        }
        if let Some(i) = &self.interp {
            if i.fps_multiplier != 2 {
                return Err(format!(
                    "首版补帧只支持 2 倍帧率，收到 {}",
                    i.fps_multiplier
                ));
            }
            if i.pad_multiple == 0 || i.pad_multiple > 256 {
                return Err(format!("pad_multiple 不合法：{}", i.pad_multiple));
            }
        }
        if self.crf > 51 {
            return Err("crf 必须在 0..=51".into());
        }
        if self.scene_cut_threshold < 1.0 || self.scene_cut_threshold > 255.0 {
            return Err("切镜阈值需在 1..=255".into());
        }
        if self.max_frames == Some(0) {
            return Err("max_frames 不能为 0".into());
        }
        if let Some(s) = self.trim_start {
            if !s.is_finite() || s < 0.0 {
                return Err(format!("trim_start 不合法：{s}"));
            }
        }
        if let Some(d) = self.trim_duration {
            if !d.is_finite() || d <= 0.0 {
                return Err(format!("trim_duration 不合法：{d}"));
            }
        }
        Ok(())
    }

    pub fn fps_multiplier(&self) -> u32 {
        self.interp
            .as_ref()
            .map(|i| i.fps_multiplier.max(1))
            .unwrap_or(1)
    }
}

/// 外部可执行文件与运行库位置。
#[derive(Debug, Clone)]
pub struct RunPaths {
    pub ffmpeg: PathBuf,
    pub ffprobe: PathBuf,
    pub worker_exe: PathBuf,
    pub runtime_dll: PathBuf,
    pub device_id: i32,
    /// 单帧推理等待超时（秒）；超时杀 worker 重启。
    pub request_timeout_secs: u64,
    pub max_worker_restarts: u32,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn job() -> PipelineJob {
        PipelineJob {
            input: "in.mp4".into(),
            output: "out.mp4".into(),
            upscale: Some(UpscaleModelConfig {
                id: "u".into(),
                path: "u.onnx".into(),
                scale: 4,
                tile: 512,
                tile_pad: 16,
                variant_downscale: 1,
            }),
            interp: None,
            crf: 18,
            encoder_preset: "veryfast".into(),
            video_encoder: "auto".into(),
            audio_mode: AudioMode::Copy,
            scene_cut_threshold: 20.0,
            max_frames: None,
            trim_start: None,
            trim_duration: None,
            out_scale: None,
        }
    }

    #[test]
    fn validates_common_cases() {
        assert!(job().validate().is_ok());
        let mut j = job();
        j.upscale = None;
        assert!(j.validate().is_err());
        let mut j = job();
        j.interp = Some(InterpModelConfig {
            id: "r".into(),
            path: "r.onnx".into(),
            pad_multiple: 64,
            fps_multiplier: 3,
        });
        assert!(j.validate().is_err());
        let mut j = job();
        j.crf = 60;
        assert!(j.validate().is_err());
        let mut j = job();
        j.trim_start = Some(0.0);
        j.trim_duration = Some(2.0);
        assert!(j.validate().is_ok());
        j.trim_duration = Some(0.0);
        assert!(j.validate().is_err());
        j.trim_duration = Some(2.0);
        j.trim_start = Some(-1.0);
        assert!(j.validate().is_err());

        // 超采样：4× 模型可缩到 2× / 1×；不能缩到 3× 或大于模型倍率
        let mut j = job();
        j.out_scale = Some(2);
        assert!(j.validate().is_ok());
        j.out_scale = Some(1);
        assert!(j.validate().is_ok());
        j.out_scale = Some(4);
        assert!(j.validate().is_ok());
        j.out_scale = Some(3);
        assert!(j.validate().is_err());
        j.out_scale = Some(8);
        assert!(j.validate().is_err());
        let mut j = job();
        j.out_scale = Some(2);
        j.upscale = None;
        j.interp = Some(InterpModelConfig {
            id: "r".into(),
            path: "r.onnx".into(),
            pad_multiple: 64,
            fps_multiplier: 2,
        });
        assert!(j.validate().is_err());
    }

    #[test]
    fn fps_multiplier_defaults_to_one() {
        assert_eq!(job().fps_multiplier(), 1);
        let mut j = job();
        j.interp = Some(InterpModelConfig {
            id: "r".into(),
            path: "r.onnx".into(),
            pad_multiple: 64,
            fps_multiplier: 2,
        });
        assert_eq!(j.fps_multiplier(), 2);
    }
}
