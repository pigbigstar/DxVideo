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
    /// 旧行为：按整数倍补帧（仅支持 2，CLI/旧任务兼容用）。
    pub fps_multiplier: u32,
    /// 目标输出帧率（如 60.0）：按时间轴补到该帧率（支持 24→60 这类非整数倍）；
    /// Some 时忽略 fps_multiplier；None 时按 fps_multiplier（2×）处理。
    #[serde(default)]
    pub target_fps: Option<f64>,
}

/// 最终输出像素尺寸（标准分辨率直出用）。
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
pub struct OutputSize {
    pub width: u32,
    pub height: u32,
}

impl OutputSize {
    pub fn new(width: u32, height: u32) -> Self {
        Self { width, height }
    }
}

/// 输出自动校验级别。
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum VerifyMode {
    /// 探测（分辨率 / 帧率 / 时长 / 音频同步）+ 全量解码输出文件（默认）。
    #[default]
    Full,
    /// 只探测，不做全量解码。
    Basic,
    /// 跳过校验（仅调试用）。
    Off,
}

impl VerifyMode {
    pub fn as_str(self) -> &'static str {
        match self {
            VerifyMode::Full => "full",
            VerifyMode::Basic => "basic",
            VerifyMode::Off => "off",
        }
    }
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
    /// 最终输出像素尺寸（如 1920×1080）：允许任意比例超采样直出标准分辨率；
    /// 与 `out_scale` 二选一。
    #[serde(default)]
    pub out_size: Option<OutputSize>,
    /// 输出自动校验级别；默认 full（探测 + 全量解码校验）。
    #[serde(default)]
    pub verify: VerifyMode,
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
        if let Some(s) = self.out_size {
            if self.out_scale.is_some() {
                return Err("输出尺寸（out_size）与输出倍率（out_scale）不能同时设置".into());
            }
            if self.upscale.is_none() {
                return Err("指定输出尺寸需要选择超分模型".into());
            }
            if s.width == 0 || s.height == 0 {
                return Err("输出尺寸必须大于 0".into());
            }
            if s.width % 2 != 0 || s.height % 2 != 0 {
                return Err(format!(
                    "输出尺寸需为偶数（yuv420p 编码要求），收到 {}×{}",
                    s.width, s.height
                ));
            }
            const MAX_EDGE: u32 = 4096;
            if s.width > MAX_EDGE || s.height > MAX_EDGE {
                return Err(format!(
                    "输出尺寸 {}×{} 超过硬件编码上限（最长边 {MAX_EDGE} 像素）",
                    s.width, s.height
                ));
            }
        }
        if let Some(o) = self.out_scale {
            match &self.upscale {
                None => {
                    if o != 1 {
                        return Err(format!("未选择放大模型时输出倍率只能为 1，收到 {o}"));
                    }
                }
                Some(u) => {
                    // 模型实际输出倍率（变体会内置一部分降采样）
                    let engine_scale = (u.scale / u.variant_downscale.max(1)).max(1);
                    if o == 0 || o > engine_scale {
                        return Err(format!(
                            "输出倍率不合法：模型 {}×（实际输出 {}×）、目标 {}×",
                            u.scale, engine_scale, o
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
            if let Some(t) = i.target_fps {
                if !t.is_finite() || t < 1.0 || t > 240.0 {
                    return Err(format!("补帧目标帧率不合法：{t}"));
                }
            } else if i.fps_multiplier != 2 {
                return Err(format!(
                    "补帧倍率只支持 2 倍（或指定目标帧率），收到 {}",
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
            out_size: None,
            verify: VerifyMode::Full,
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
            target_fps: None,
        });
        assert!(j.validate().is_err());
        // 指定目标帧率时不再要求整数倍率（24→60 这类非整数倍可用）
        let mut j = job();
        j.interp = Some(InterpModelConfig {
            id: "r".into(),
            path: "r.onnx".into(),
            pad_multiple: 64,
            fps_multiplier: 2,
            target_fps: Some(60.0),
        });
        assert!(j.validate().is_ok());
        j.interp.as_mut().unwrap().target_fps = Some(0.0);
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

        // 超采样：4× 模型可缩到 4× / 3×（4K）/ 2× / 1×；不能超过模型实际输出倍率
        let mut j = job();
        j.out_scale = Some(2);
        assert!(j.validate().is_ok());
        j.out_scale = Some(1);
        assert!(j.validate().is_ok());
        j.out_scale = Some(4);
        assert!(j.validate().is_ok());
        j.out_scale = Some(3);
        assert!(j.validate().is_ok());
        j.out_scale = Some(8);
        assert!(j.validate().is_err());
        // 2× 变体（实际输出只有 2×）时不能再要求 3×
        let mut j = job();
        j.upscale.as_mut().unwrap().variant_downscale = 2;
        j.out_scale = Some(2);
        assert!(j.validate().is_ok());
        j.out_scale = Some(3);
        assert!(j.validate().is_err());
        let mut j = job();
        j.out_scale = Some(2);
        j.upscale = None;
        j.interp = Some(InterpModelConfig {
            id: "r".into(),
            path: "r.onnx".into(),
            pad_multiple: 64,
            fps_multiplier: 2,
            target_fps: None,
        });
        assert!(j.validate().is_err());
    }

    #[test]
    fn validates_output_size_rules() {
        let mut j = job();
        j.out_size = Some(OutputSize::new(1920, 1080));
        assert!(j.validate().is_ok(), "{:?}", j.validate());
        // 与 out_scale 互斥
        j.out_scale = Some(2);
        assert!(j.validate().is_err());
        j.out_scale = None;
        // 奇数宽高不行（yuv420p）
        j.out_size = Some(OutputSize::new(1921, 1080));
        assert!(j.validate().is_err());
        // 超过 4096 上限
        j.out_size = Some(OutputSize::new(5120, 2880));
        assert!(j.validate().is_err());
        // 没有超分模型时不能指定输出尺寸
        j.out_size = Some(OutputSize::new(1920, 1080));
        j.upscale = None;
        j.interp = Some(InterpModelConfig {
            id: "r".into(),
            path: "r.onnx".into(),
            pad_multiple: 64,
            fps_multiplier: 2,
            target_fps: None,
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
            target_fps: None,
        });
        assert_eq!(j.fps_multiplier(), 2);
    }
}
