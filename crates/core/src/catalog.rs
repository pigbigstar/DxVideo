use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::error::{CoreError, Result};

pub const BUILTIN_CATALOG_JSON: &str = include_str!("../../../models/catalog.json");

/// 模型变体：与规范文件同一网络权重，但自带融合的降采样尾部（键为缩小倍率，如 "2"）。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ModelVariant {
    pub file: String,
    pub sha256: String,
    #[serde(default)]
    pub size_bytes: Option<u64>,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ModelKind {
    Upscale,
    Interp,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ModelStatus {
    Verified,
    Pending,
}

impl ModelStatus {
    pub fn is_verified(self) -> bool {
        matches!(self, ModelStatus::Verified)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ModelSpec {
    pub id: String,
    pub kind: ModelKind,
    /// 界面上给普通用户看的友好名（不含技术术语）。
    pub name: String,
    /// 上游模型原名（如 Real-ESRGAN x4plus），界面在下拉框里附在友好名后面。
    #[serde(default)]
    pub orig_name: Option<String>,
    pub role: String,
    pub status: ModelStatus,
    /// 相对 models 目录的 ONNX 路径；pending 模型为空。
    #[serde(default)]
    pub file: Option<String>,
    #[serde(default)]
    pub sha256: Option<String>,
    #[serde(default)]
    pub size_bytes: Option<u64>,
    /// 超分倍率（仅 upscale）。
    #[serde(default)]
    pub scale: Option<u32>,
    #[serde(default)]
    pub tile: Option<u32>,
    #[serde(default)]
    pub tile_pad: Option<u32>,
    /// 补帧输入对齐倍数（RIFE 为 64）。
    #[serde(default)]
    pub pad_multiple: Option<u32>,
    /// 补帧一次插帧的倍率（仅 interp）。
    #[serde(default)]
    pub fps_multiplier: Option<u32>,
    #[serde(default)]
    pub source: Option<String>,
    #[serde(default)]
    pub license: Option<String>,
    #[serde(default)]
    pub download_url: Option<String>,
    #[serde(default)]
    pub notes: Option<String>,
    /// 可选的降采样变体（键为缩小倍率，如 "2"），供超采样直接输出更低倍率、省去 CPU 缩小。
    #[serde(default)]
    pub variants: std::collections::BTreeMap<String, ModelVariant>,
}

impl ModelSpec {
    pub fn is_ready(&self) -> bool {
        self.status.is_verified() && self.file.is_some() && self.sha256.is_some()
    }

    pub fn upscale_scale(&self) -> Result<u32> {
        if self.kind != ModelKind::Upscale {
            return Err(CoreError::Validation(format!("{} 不是超分模型", self.id)));
        }
        self.scale
            .filter(|s| *s >= 1)
            .ok_or_else(|| CoreError::Validation(format!("{} 缺少 scale", self.id)))
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Catalog {
    #[serde(default = "default_schema")]
    pub schema: u32,
    pub models: Vec<ModelSpec>,
}

fn default_schema() -> u32 {
    1
}

impl Catalog {
    /// 解析仓库内嵌的 `models/catalog.json`。
    pub fn builtin() -> Result<Self> {
        let c: Catalog = serde_json::from_str(BUILTIN_CATALOG_JSON)?;
        c.validate()?;
        Ok(c)
    }

    pub fn load(path: &Path) -> Result<Self> {
        let raw = std::fs::read_to_string(path)?;
        let c: Catalog = serde_json::from_str(&raw)?;
        c.validate()?;
        Ok(c)
    }

    fn validate(&self) -> Result<()> {
        let mut seen = std::collections::HashSet::new();
        for m in &self.models {
            if m.id.trim().is_empty() {
                return Err(CoreError::Validation("模型缺少 id".into()));
            }
            if !seen.insert(m.id.as_str()) {
                return Err(CoreError::Validation(format!("模型 id 重复：{}", m.id)));
            }
            if m.status == ModelStatus::Verified {
                let file = m
                    .file
                    .as_deref()
                    .ok_or_else(|| CoreError::Validation(format!("{} 已验证但缺少 file", m.id)))?;
                if file.contains("..") || Path::new(file).is_absolute() {
                    return Err(CoreError::Validation(format!(
                        "{} 的 file 必须是 models 目录内的相对路径",
                        m.id
                    )));
                }
                let sha = m.sha256.as_deref().ok_or_else(|| {
                    CoreError::Validation(format!("{} 已验证但缺少 sha256", m.id))
                })?;
                if sha.len() != 64 || !sha.bytes().all(|b| b.is_ascii_hexdigit()) {
                    return Err(CoreError::Validation(format!(
                        "{} 的 sha256 格式不正确",
                        m.id
                    )));
                }
                for (key, v) in &m.variants {
                    if key.contains("..")
                        || v.file.contains("..")
                        || Path::new(&v.file).is_absolute()
                    {
                        return Err(CoreError::Validation(format!(
                            "{} 的变体 file 必须是 models 目录内的相对路径",
                            m.id
                        )));
                    }
                    if v.sha256.len() != 64 || !v.sha256.bytes().all(|b| b.is_ascii_hexdigit()) {
                        return Err(CoreError::Validation(format!(
                            "{} 变体 {key} 的 sha256 格式不正确",
                            m.id
                        )));
                    }
                }
                match m.kind {
                    ModelKind::Upscale => {
                        if m.scale.unwrap_or(0) == 0 {
                            return Err(CoreError::Validation(format!(
                                "{} 超分模型缺少 scale",
                                m.id
                            )));
                        }
                    }
                    ModelKind::Interp => {
                        if m.pad_multiple.unwrap_or(0) == 0 || m.fps_multiplier.unwrap_or(0) < 2 {
                            return Err(CoreError::Validation(format!(
                                "{} 补帧模型缺少 pad_multiple/fps_multiplier",
                                m.id
                            )));
                        }
                    }
                }
            }
        }
        Ok(())
    }

    pub fn get(&self, id: &str) -> Result<&ModelSpec> {
        self.models
            .iter()
            .find(|m| m.id == id)
            .ok_or_else(|| CoreError::NotFound(format!("模型 {id}")))
    }

    pub fn verified(&self, kind: ModelKind) -> Vec<&ModelSpec> {
        self.models
            .iter()
            .filter(|m| m.kind == kind && m.is_ready())
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builtin_catalog_is_valid_and_has_five_curated_models() {
        let c = Catalog::builtin().unwrap();
        assert_eq!(c.models.len(), 5);
        assert_eq!(c.models.iter().filter(|m| m.is_ready()).count(), 5);
        assert_eq!(c.verified(ModelKind::Upscale).len(), 4);
        assert_eq!(c.verified(ModelKind::Interp).len(), 1);
        // 全部模型都补齐了原模型名（界面下拉框展示用）
        assert!(c.models.iter().all(|m| m.orig_name.is_some()));
        let nomos = c.get("nomosuni-2x").unwrap();
        assert_eq!(nomos.kind, ModelKind::Upscale);
        assert_eq!(nomos.scale, Some(2));
        assert_eq!(
            nomos.orig_name.as_deref(),
            Some("2x-NomosUni_span_multijpg")
        );
        let plksr = c.get("realplksr-webphoto-4x").unwrap();
        assert_eq!(plksr.kind, ModelKind::Upscale);
        assert_eq!(plksr.scale, Some(4));
        assert_eq!(plksr.tile_pad, Some(48));
        let anim = c.get("animevideov3-4x").unwrap();
        assert_eq!(anim.kind, ModelKind::Upscale);
        assert_eq!(anim.scale, Some(4));
        assert_eq!(anim.tile, Some(512));
        assert!(anim.license.as_deref().unwrap_or("").starts_with("BSD-3"));
        let janai = c.get("animejanai-v3-sharp-2x").unwrap();
        assert_eq!(janai.scale, Some(2));
        assert!(janai.license.as_deref().unwrap_or("").contains("NC"));
        let rife = c.get("rife-4.26").unwrap();
        assert_eq!(rife.kind, ModelKind::Interp);
        assert_eq!(rife.pad_multiple, Some(64));
    }

    #[test]
    fn unknown_model_is_not_found() {
        let c = Catalog::builtin().unwrap();
        assert!(matches!(c.get("nope"), Err(CoreError::NotFound(_))));
    }

    #[test]
    fn variants_are_declared_for_builtin_models() {
        let c = Catalog::builtin().unwrap();
        let anim = c.get("animevideov3-4x").unwrap();
        assert!(anim.variants.contains_key("2"));
        // 4× 主力模型自带 2× 降采样变体（720p 超采样直达路径）
        let v = &anim.variants["2"];
        assert!(v.size_bytes.unwrap_or(0) > 0);
        let mut c = c;
        let anim_idx = c
            .models
            .iter()
            .position(|m| m.id == "animevideov3-4x")
            .unwrap();
        c.models[anim_idx].variants.get_mut("2").unwrap().sha256 = "bad".into();
        assert!(c.validate().is_err());
    }

    #[test]
    fn bad_sha_is_rejected() {
        let mut c = Catalog::builtin().unwrap();
        c.models[1].sha256 = Some("xyz".into());
        assert!(c.validate().is_err());
    }
}
