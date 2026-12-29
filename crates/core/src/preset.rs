use std::collections::HashSet;
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::catalog::{Catalog, ModelKind};
use crate::error::{write_json_atomic, CoreError, Result};

pub const PRESET_SCHEMA: u32 = 1;

/// 三张主卡片。
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Hash)]
#[serde(rename_all = "snake_case")]
pub enum Card {
    Clarity,
    Smoothness,
    Both,
}

impl Card {
    pub fn title_zh(self) -> &'static str {
        match self {
            Card::Clarity => "高清放大",
            Card::Smoothness => "补帧",
            Card::Both => "一起做",
        }
    }

    pub fn description_zh(self) -> &'static str {
        match self {
            Card::Clarity => "画面更大，细节更清楚",
            Card::Smoothness => "帧率翻倍，动作更顺滑",
            Card::Both => "放大画面，同时补帧；慢一些",
        }
    }

    pub fn builtin_id(self) -> &'static str {
        match self {
            Card::Clarity => "clarity",
            Card::Smoothness => "smoothness",
            Card::Both => "both",
        }
    }

    pub fn all() -> [Card; 3] {
        [Card::Clarity, Card::Smoothness, Card::Both]
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
#[derive(Default)]
pub enum AudioMode {
    /// 音频流直接复制；编码器不兼容时由引擎回退到 AAC。
    #[default]
    Copy,
    /// 总是重新编码为 AAC，用于源音频编码无法装进 MP4 的情况。
    Aac,
    /// 丢弃音频。
    None,
}

fn default_schema() -> u32 {
    PRESET_SCHEMA
}
fn default_fps_multiplier() -> u32 {
    1
}
fn default_crf() -> u8 {
    18
}
fn default_encoder_preset() -> String {
    "veryfast".into()
}
fn default_container() -> String {
    "mp4".into()
}
fn default_suffix() -> String {
    "_enhanced".into()
}
fn default_cut() -> f32 {
    20.0
}
fn default_encoder() -> String {
    "auto".into()
}

/// 一次视频处理的全部可保存参数。只描述“怎么处理”，不含路径等环境设置。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Preset {
    #[serde(default = "default_schema")]
    pub schema: u32,
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub card: Option<Card>,
    #[serde(default)]
    pub upscale_model: Option<String>,
    #[serde(default)]
    pub interp_model: Option<String>,
    #[serde(default = "default_fps_multiplier")]
    pub fps_multiplier: u32,
    #[serde(default = "default_crf")]
    pub crf: u8,
    #[serde(default = "default_encoder_preset")]
    pub encoder_preset: String,
    #[serde(default = "default_encoder")]
    pub video_encoder: String,
    #[serde(default = "default_container")]
    pub container: String,
    #[serde(default = "default_suffix")]
    pub output_suffix: String,
    #[serde(default = "default_cut")]
    pub scene_cut_threshold: f32,
    #[serde(default)]
    pub tile_override: Option<u32>,
    #[serde(default)]
    pub audio_mode: AudioMode,
}

impl Preset {
    pub fn uses_upscale(&self) -> bool {
        self.upscale_model.is_some()
    }

    pub fn uses_interp(&self) -> bool {
        self.interp_model.is_some()
    }

    /// 结构 + 目录一致性校验；返回所有问题，方便界面一次列全。
    pub fn validate(&self, catalog: &Catalog) -> Vec<String> {
        let mut errs = Vec::new();
        if self.schema != PRESET_SCHEMA {
            errs.push(format!(
                "预设 schema 为 {}，当前只支持 {PRESET_SCHEMA}",
                self.schema
            ));
        }
        if self.id.trim().is_empty() {
            errs.push("预设缺少 id".into());
        }
        if self.name.trim().is_empty() {
            errs.push("预设缺少名称".into());
        }
        if !self.uses_upscale() && !self.uses_interp() {
            errs.push("至少选择一个处理模型（放大或补帧）".into());
        }
        if let Some(id) = &self.upscale_model {
            match catalog.get(id) {
                Ok(m) if m.kind == ModelKind::Upscale => {
                    if !m.is_ready() {
                        errs.push(format!("模型 {id} 尚未验证，暂不能用于处理"));
                    }
                }
                Ok(_) => errs.push(format!("{id} 不是超分模型")),
                Err(e) => errs.push(e.to_string()),
            }
            if let Some(t) = self.tile_override {
                if !(64..=2048).contains(&t) || t % 32 != 0 {
                    errs.push("tile_override 需为 64..=2048 且是 32 的倍数".into());
                }
            }
        }
        if let Some(id) = &self.interp_model {
            match catalog.get(id) {
                Ok(m) if m.kind == ModelKind::Interp => {
                    if !m.is_ready() {
                        errs.push(format!("模型 {id} 尚未验证，暂不能用于处理"));
                    }
                }
                Ok(_) => errs.push(format!("{id} 不是补帧模型")),
                Err(e) => errs.push(e.to_string()),
            }
            if self.fps_multiplier < 2 {
                errs.push("启用补帧时 fps_multiplier 至少为 2".into());
            } else if self.fps_multiplier != 2 {
                errs.push("首版补帧只支持 2 倍帧率".into());
            }
        }
        if self.crf > 51 {
            errs.push("crf 必须在 0..=51".into());
        }
        const ENC_PRESETS: [&str; 9] = [
            "ultrafast",
            "superfast",
            "veryfast",
            "faster",
            "fast",
            "medium",
            "slow",
            "slower",
            "veryslow",
        ];
        if !ENC_PRESETS.contains(&self.encoder_preset.as_str()) {
            errs.push(format!("未知的编码速度档：{}", self.encoder_preset));
        }
        const VIDEO_ENCODERS: [&str; 5] = ["auto", "h264_nvenc", "h264_qsv", "h264_amf", "libx264"];
        if !VIDEO_ENCODERS.contains(&self.video_encoder.as_str()) {
            errs.push(format!("未知的视频编码器：{}", self.video_encoder));
        }
        if self.container != "mp4" {
            errs.push("首版只支持 mp4 输出".into());
        }
        if self
            .output_suffix
            .contains(['/', '\\', ':', '*', '?', '"', '<', '>', '|'])
        {
            errs.push("输出后缀不能包含路径或非法文件名字符".into());
        }
        if !(self.scene_cut_threshold >= 1.0 && self.scene_cut_threshold <= 255.0) {
            errs.push("scene_cut_threshold 需在 1..=255".into());
        }
        errs
    }

    pub fn check(&self, catalog: &Catalog) -> Result<()> {
        let errs = self.validate(catalog);
        if errs.is_empty() {
            Ok(())
        } else {
            Err(CoreError::Validation(errs.join("；")))
        }
    }
}

/// 内置只读预设：三张卡片各一个。
pub fn builtin_presets() -> Vec<Preset> {
    vec![
        Preset {
            schema: PRESET_SCHEMA,
            id: Card::Clarity.builtin_id().into(),
            name: "高清放大".into(),
            description: "画面更大，细节更清楚".into(),
            card: Some(Card::Clarity),
            upscale_model: Some("esrgan-x4plus-anime".into()),
            interp_model: None,
            fps_multiplier: 1,
            crf: 18,
            encoder_preset: "veryfast".into(),
            video_encoder: "auto".into(),
            container: "mp4".into(),
            output_suffix: "_clear".into(),
            scene_cut_threshold: 20.0,
            tile_override: None,
            audio_mode: AudioMode::Copy,
        },
        Preset {
            schema: PRESET_SCHEMA,
            id: Card::Smoothness.builtin_id().into(),
            name: "补帧".into(),
            description: "帧率翻倍，动作更顺滑".into(),
            card: Some(Card::Smoothness),
            upscale_model: None,
            interp_model: Some("rife-4.26".into()),
            fps_multiplier: 2,
            crf: 18,
            encoder_preset: "veryfast".into(),
            video_encoder: "auto".into(),
            container: "mp4".into(),
            output_suffix: "_smooth".into(),
            scene_cut_threshold: 20.0,
            tile_override: None,
            audio_mode: AudioMode::Copy,
        },
        Preset {
            schema: PRESET_SCHEMA,
            id: Card::Both.builtin_id().into(),
            name: "一起做".into(),
            description: "放大画面，同时补帧；慢一些".into(),
            card: Some(Card::Both),
            upscale_model: Some("esrgan-x4plus-anime".into()),
            interp_model: Some("rife-4.26".into()),
            fps_multiplier: 2,
            crf: 18,
            encoder_preset: "veryfast".into(),
            video_encoder: "auto".into(),
            container: "mp4".into(),
            output_suffix: "_enhanced".into(),
            scene_cut_threshold: 20.0,
            tile_override: None,
            audio_mode: AudioMode::Copy,
        },
    ]
}

pub fn preset_for_card(card: Card) -> Preset {
    builtin_presets()
        .into_iter()
        .find(|p| p.card == Some(card))
        .expect("每张卡片都有内置预设")
}

/// 用户预设文件：`%LOCALAPPDATA%\DxVideo\presets.json`。
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct PresetStore {
    #[serde(default = "default_schema")]
    pub schema: u32,
    #[serde(default)]
    pub presets: Vec<Preset>,
}

impl PresetStore {
    pub fn load(path: &Path) -> Result<Self> {
        if !path.exists() {
            return Ok(Self {
                schema: PRESET_SCHEMA,
                presets: Vec::new(),
            });
        }
        let raw = std::fs::read_to_string(path)?;
        let s: PresetStore = serde_json::from_str(&raw)?;
        if s.schema != PRESET_SCHEMA {
            return Err(CoreError::Validation(format!(
                "用户预设文件 schema 为 {}，当前只支持 {PRESET_SCHEMA}",
                s.schema
            )));
        }
        let mut ids = HashSet::new();
        for p in &s.presets {
            if !ids.insert(p.id.as_str()) {
                return Err(CoreError::Validation(format!("用户预设 id 重复：{}", p.id)));
            }
        }
        Ok(s)
    }

    pub fn save(&self, path: &Path) -> Result<()> {
        write_json_atomic(path, self)
    }

    /// 新增或按 id 覆盖。名称不能与另一个预设重复。
    pub fn upsert(&mut self, preset: Preset, catalog: &Catalog) -> Result<()> {
        preset.check(catalog)?;
        if builtin_presets().iter().any(|b| b.id == preset.id) {
            return Err(CoreError::Validation(format!(
                "预设 id「{}」与内置预设冲突，请换一个",
                preset.id
            )));
        }
        if let Some(other) = self
            .presets
            .iter()
            .find(|p| p.name.eq_ignore_ascii_case(&preset.name) && p.id != preset.id)
        {
            return Err(CoreError::Validation(format!(
                "已有同名预设「{}」",
                other.name
            )));
        }
        match self.presets.iter_mut().find(|p| p.id == preset.id) {
            Some(slot) => *slot = preset,
            None => self.presets.push(preset),
        }
        Ok(())
    }

    pub fn remove(&mut self, id: &str) -> Result<Preset> {
        let idx = self
            .presets
            .iter()
            .position(|p| p.id == id)
            .ok_or_else(|| CoreError::NotFound(format!("用户预设 {id}")))?;
        Ok(self.presets.remove(idx))
    }

    /// 按 id 查：先内置，后用户。返回 (预设, 是否内置)。
    pub fn find(&self, id: &str) -> Option<(Preset, bool)> {
        if let Some(p) = builtin_presets().into_iter().find(|p| p.id == id) {
            return Some((p, true));
        }
        self.presets
            .iter()
            .find(|p| p.id == id)
            .cloned()
            .map(|p| (p, false))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::error::CoreError;

    fn tmp_path(name: &str) -> std::path::PathBuf {
        let dir =
            std::env::temp_dir().join(format!("dxvideo-core-test-{}-{}", name, std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir.join("presets.json")
    }

    #[test]
    fn builtins_are_valid_for_builtin_catalog() {
        let c = Catalog::builtin().unwrap();
        for p in builtin_presets() {
            assert!(p.validate(&c).is_empty(), "{}: {:?}", p.id, p.validate(&c));
        }
    }

    #[test]
    fn preset_without_any_model_is_rejected() {
        let c = Catalog::builtin().unwrap();
        let mut p = preset_for_card(Card::Clarity);
        p.upscale_model = None;
        p.interp_model = None;
        assert!(!p.validate(&c).is_empty());
    }

    #[test]
    fn pending_or_wrong_kind_model_is_rejected() {
        let mut c = Catalog::builtin().unwrap();
        let drunet = c.models.iter_mut().find(|m| m.id == "drunet").unwrap();
        drunet.status = crate::catalog::ModelStatus::Pending;
        let mut p = preset_for_card(Card::Clarity);
        p.upscale_model = Some("drunet".into()); // 临时标记为 pending
        assert!(p.validate(&c).iter().any(|e| e.contains("尚未验证")));
        p.upscale_model = Some("rife-4.26".into()); // interp
        assert!(p.validate(&c).iter().any(|e| e.contains("不是超分模型")));
    }

    #[test]
    fn user_preset_roundtrip_and_conflict_rules() {
        let c = Catalog::builtin().unwrap();
        let path = tmp_path("presets");
        let mut store = PresetStore::load(&path).unwrap();

        let mut p = preset_for_card(Card::Clarity);
        p.id = "my-anime".into();
        p.name = "我的动漫".into();
        p.crf = 16;
        store.upsert(p.clone(), &c).unwrap();
        store.save(&path).unwrap();

        let loaded = PresetStore::load(&path).unwrap();
        assert_eq!(loaded.presets.len(), 1);
        assert_eq!(loaded.presets[0].crf, 16);

        // 覆盖同一 id 不报重复
        let mut p2 = p.clone();
        p2.crf = 20;
        store.upsert(p2, &c).unwrap();
        assert_eq!(store.presets.len(), 1);
        assert_eq!(store.presets[0].crf, 20);

        // 与内置 id 冲突被拒绝
        let mut clash = p.clone();
        clash.id = "clarity".into();
        assert!(matches!(
            store.upsert(clash, &c),
            Err(CoreError::Validation(_))
        ));

        // 同名不同 id 被拒绝
        let mut same_name = p.clone();
        same_name.id = "another".into();
        assert!(matches!(
            store.upsert(same_name, &c),
            Err(CoreError::Validation(_))
        ));
    }

    #[test]
    fn remove_only_removes_user_presets() {
        let c = Catalog::builtin().unwrap();
        let mut store = PresetStore::default();
        assert!(store.remove("clarity").is_err());
        let mut p = preset_for_card(Card::Smoothness);
        p.id = "mine".into();
        p.name = "我的".into();
        store.upsert(p, &c).unwrap();
        assert_eq!(store.remove("mine").unwrap().id, "mine");
        assert!(store.presets.is_empty());
    }

    #[test]
    fn find_prefers_builtin_then_user() {
        let c = Catalog::builtin().unwrap();
        let mut store = PresetStore::default();
        assert!(store.find("clarity").unwrap().1);
        assert!(store.find("nope").is_none());
        let mut p = preset_for_card(Card::Clarity);
        p.id = "mine".into();
        p.name = "我的".into();
        store.upsert(p, &c).unwrap();
        assert!(!store.find("mine").unwrap().1);
    }
}
