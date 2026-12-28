use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::error::{write_json_atomic, CoreError, Result};
use crate::preset::AudioMode;

pub const SETTINGS_SCHEMA: u32 = 1;

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Quality {
    Standard,
    High,
    Max,
}

impl Quality {
    pub fn crf(self) -> u8 {
        match self {
            Quality::Standard => 22,
            Quality::High => 18,
            Quality::Max => 15,
        }
    }
}

impl Default for Quality {
    fn default() -> Self {
        Quality::High
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Performance {
    /// 自动：tile 用模型默认值，显存不足自动减半。
    Auto,
    /// 更快：更小的 tile + 更快的编码档。
    Faster,
    /// 更好：保持默认 tile + 更慢的编码档。
    Better,
}

impl Default for Performance {
    fn default() -> Self {
        Performance::Auto
    }
}

fn default_schema() -> u32 {
    SETTINGS_SCHEMA
}
fn default_device() -> i32 {
    0
}
fn default_audio_mode() -> AudioMode {
    AudioMode::Copy
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Settings {
    #[serde(default = "default_schema")]
    pub schema: u32,
    /// 默认输出目录；None = 输出到输入文件旁边。
    #[serde(default)]
    pub output_dir: Option<String>,
    #[serde(default)]
    pub quality: Quality,
    #[serde(default)]
    pub performance: Performance,
    /// DirectML 设备序号；0 通常是独显。
    #[serde(default = "default_device")]
    pub device_id: i32,
    #[serde(default)]
    pub models_dir: Option<String>,
    #[serde(default)]
    pub runtime_dll: Option<String>,
    #[serde(default)]
    pub ffmpeg_path: Option<String>,
    #[serde(default)]
    pub ffprobe_path: Option<String>,
    /// 完成时是否弹系统通知（P3 用）。
    #[serde(default = "default_true")]
    pub notify_on_finish: bool,
    #[serde(default = "default_audio_mode")]
    pub audio_mode: AudioMode,
}

fn default_true() -> bool {
    true
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            schema: SETTINGS_SCHEMA,
            output_dir: None,
            quality: Quality::High,
            performance: Performance::Auto,
            device_id: 0,
            models_dir: None,
            runtime_dll: None,
            ffmpeg_path: None,
            ffprobe_path: None,
            notify_on_finish: true,
            audio_mode: AudioMode::Copy,
        }
    }
}

impl Settings {
    pub fn load(path: &Path) -> Result<Self> {
        if !path.exists() {
            return Ok(Self::default());
        }
        let raw = std::fs::read_to_string(path)?;
        let s: Settings = serde_json::from_str(&raw)?;
        if s.schema != SETTINGS_SCHEMA {
            return Err(CoreError::Validation(format!(
                "设置文件 schema 为 {}，当前只支持 {SETTINGS_SCHEMA}",
                s.schema
            )));
        }
        Ok(s)
    }

    pub fn save(&self, path: &Path) -> Result<()> {
        write_json_atomic(path, self)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_settings_are_stable() {
        let s = Settings::default();
        assert_eq!(s.quality, Quality::High);
        assert_eq!(s.quality.crf(), 18);
        assert_eq!(s.device_id, 0);
        assert!(s.output_dir.is_none());
        let j = serde_json::to_string(&s).unwrap();
        let back: Settings = serde_json::from_str(&j).unwrap();
        assert_eq!(s, back);
    }

    #[test]
    fn missing_fields_get_defaults() {
        let s: Settings = serde_json::from_str(r#"{"schema":1}"#).unwrap();
        assert_eq!(s, Settings::default());
    }

    #[test]
    fn save_and_load_roundtrip() {
        let dir = std::env::temp_dir().join(format!("10ve-settings-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let path = dir.join("settings.json");
        let mut s = Settings::default();
        s.output_dir = Some("D:/out".into());
        s.performance = Performance::Faster;
        s.save(&path).unwrap();
        assert_eq!(Settings::load(&path).unwrap(), s);
        assert_eq!(Settings::load(&dir.join("missing.json")).unwrap(), Settings::default());
    }

    #[test]
    fn wrong_schema_is_rejected() {
        let dir = std::env::temp_dir().join(format!("10ve-settings-bad-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("settings.json");
        std::fs::write(&path, r#"{"schema":99}"#).unwrap();
        assert!(Settings::load(&path).is_err());
    }
}
