//! DxVideo 引擎层：探测、端到端管线、进度事件与暂停/取消。

pub mod control;
pub mod downscale;
pub mod encoder;
pub mod error;
pub mod job;
pub mod output;
pub mod pipeline;
pub mod probe;
pub mod progress;

pub use control::{Control, ControlState};
pub use downscale::{downscale_rgb, downscale_rgb_to};
pub use encoder::{encoder_display_zh, resolve_video_encoder};
pub use error::{EngineError, EngineResult};
pub use job::{InterpModelConfig, PipelineJob, RunPaths, UpscaleModelConfig};
pub use output::{resolve_output_path, unique_output_path};
pub use pipeline::{run_pipeline, RunSummary, MAX_OUTPUT_EDGE};
pub use probe::{parse_ffprobe_json, probe};
pub use progress::{Progress, Stage};
