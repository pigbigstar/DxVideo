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
pub mod verify;

pub use control::{Control, ControlState};
pub use downscale::{downscale_rgb, downscale_rgb_to};
pub use encoder::{encoder_display_zh, resolve_video_encoder};
pub use error::{EngineError, EngineResult};
pub use job::{
    InterpModelConfig, OutputSize, PipelineJob, RunPaths, UpscaleModelConfig, VerifyMode,
};
pub use output::{deterministic_output_path, resolve_output_path, unique_output_path};
pub use pipeline::{run_pipeline, RunSummary, MAX_OUTPUT_EDGE};
pub use probe::{parse_ffprobe_detail, parse_ffprobe_json, probe, probe_detail, MediaDetail};
pub use progress::{Progress, Stage};
pub use verify::{
    expected_audio_secs, parse_progress_frames, quick_probe, verify_output, VerificationReport,
    VerifyExpect,
};
