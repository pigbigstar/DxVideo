//! DxVideo 领域层：不依赖任何 I/O 之外的运行时，可被 CLI、引擎和未来 Tauri 外壳共用。

pub mod catalog;
pub mod error;
pub mod media;
pub mod paths;
pub mod preset;
pub mod recommend;
pub mod settings;
pub mod task;

pub use catalog::{Catalog, ModelKind, ModelSpec, ModelStatus};
pub use error::CoreError;
pub use media::MediaInfo;
pub use preset::{builtin_presets, preset_for_card, AudioMode, Card, Preset, PresetStore};
pub use recommend::{
    recommend, smoothness_reason, suggest_upscale_model, ContentHint, Recommendation,
    SMOOTH_SOURCE_MIN_FPS, SMOOTH_TARGET_FPS,
};
pub use settings::{Performance, Quality, Settings};
pub use task::{Task, TaskStatus, TaskStore};
