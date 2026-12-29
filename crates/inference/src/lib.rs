//! DxVideo 推理层。
//!
//! 约定：
//! - 推理固定走 ONNX Runtime 的 DirectML EP，运行库由 `onnxruntime.dll` 动态加载（`ort` 的 `load-dynamic`）。
//! - 帧数据统一是 `rgb24`（`w * h * 3` 字节），模型输入/输出的归一化在引擎内部完成。
//! - 超分按 tile 分块并带重叠区边缘；显存不足时自动把 tile 减半并重建会话重试。
//! - 补帧（RIFE）要求宽高是 `pad_multiple`（64）的倍数，内部边缘复制填充，输出裁回原尺寸。

pub mod error;
pub mod interp;
pub mod models;
pub mod runtime;
pub mod upscale;

pub use error::{InferenceError, InferenceResult};
pub use interp::{scene_mad, InterpEngine, InterpOptions};
pub use models::{
    download_model, ensure_model, ensure_upscale_variant, import_model, model_status,
    verify_model_file, ModelFileState, ModelStatusInfo,
};
pub use runtime::Runtime;
pub use upscale::{tile_starts, UpscaleEngine, UpscaleOptions};
