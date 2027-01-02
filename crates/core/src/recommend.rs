use serde::{Deserialize, Serialize};

use crate::catalog::{Catalog, ModelKind};
use crate::media::MediaInfo;
use crate::preset::Card;

/// 画面内容提示。P1 由命令行 `--content anime|live|auto` 传入；
/// P2 可由界面让用户选（“这是动画还是实拍”），或以后用抽帧分类器自动判断。
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
#[derive(Default)]
pub enum ContentHint {
    #[default]
    Auto,
    Anime,
    LiveAction,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Recommendation {
    pub card: Card,
    /// 0..1；规则命中越明确越高。
    pub confidence: f32,
    /// 给用户看的一句话理由（中文、不含术语）。
    pub reasons: Vec<String>,
    pub needs_clarity: bool,
    pub needs_smoothness: bool,
    pub suggested_upscale_model: Option<String>,
    pub suggested_interp_model: Option<String>,
    pub target_fps: Option<f64>,
}

/// 默认补帧目标：源帧率不足 60 帧时统一补到 60 帧（与界面「补到 60 帧」一致）。
pub const SMOOTH_TARGET_FPS: f64 = 60.0;
/// 源帧率达到该值视为已经足够流畅，不再推荐补帧（与界面 `targetOutFps` 一致）。
pub const SMOOTH_SOURCE_MIN_FPS: f64 = 59.5;

/// 给用户看的补帧理由（不含术语）；CLI 在默认 2× 模式下会按实际输出帧率重新生成同一句。
pub fn smoothness_reason(src_fps: f64, out_fps: f64) -> String {
    format!(
        "现在每秒 {} 帧，补到每秒 {} 帧后动作更顺滑",
        src_fps.round() as u32,
        out_fps.round() as u32
    )
}

/// 首版推荐规则（纯函数，便于单测）：
/// - 画面偏小（高度 < 1080）→ 需要更清楚
/// - 1080p 但码率偏低（< 2.5 Mbps）→ 需要更清楚
/// - 帧率 < 59.5 且 > 1 → 需要更流畅（推荐补到 60 帧）
/// - 两个都要 → “两个都要”；只有一个满足 → 对应卡片；都不满足 → 仍推荐“更清楚”但置信度低
/// - 模型：动画优先动漫模型；实拍优先实拍模型（若未验证则回退到已验证的超分模型）
pub fn recommend(media: &MediaInfo, hint: ContentHint, catalog: &Catalog) -> Recommendation {
    let h = media.height;
    let low_res = h < 1080;
    let low_bitrate = media
        .video_bitrate_bps
        .map(|b| b > 0 && b < 2_500_000)
        .unwrap_or(false);
    let needs_clarity = h <= 1080 && (low_res || low_bitrate);
    let needs_smoothness = media.fps > 1.0 && media.fps < SMOOTH_SOURCE_MIN_FPS;

    let mut reasons = Vec::new();
    if low_res {
        reasons.push(format!(
            "画面只有 {}×{}，放大后细节会更清楚",
            media.width, h
        ));
    } else if low_bitrate {
        reasons.push("画面压缩得比较厉害，修复一下会更清楚".into());
    }
    if needs_smoothness {
        reasons.push(smoothness_reason(media.fps, SMOOTH_TARGET_FPS));
    }
    if !needs_clarity && !needs_smoothness {
        reasons.push("这个视频已经又清晰又流畅；想再提升也可以手动选择".into());
    } else if !needs_clarity && needs_smoothness {
        reasons.push("清晰度已经不错，主要提升流畅度".into());
    } else if needs_clarity && !needs_smoothness {
        reasons.push("帧率已经足够流畅，主要提升清晰度".into());
    }

    let (card, confidence) = match (needs_clarity, needs_smoothness) {
        (true, true) => (Card::Both, 0.9),
        (true, false) => (Card::Clarity, 0.85),
        (false, true) => (Card::Smoothness, 0.8),
        (false, false) => (Card::Clarity, 0.3),
    };

    let suggested_upscale_model = if needs_clarity {
        suggest_upscale_model(catalog, hint)
    } else {
        None
    };
    let suggested_interp_model = if needs_smoothness {
        catalog
            .verified(ModelKind::Interp)
            .first()
            .map(|m| m.id.clone())
    } else {
        None
    };
    let target_fps = if needs_smoothness {
        Some(SMOOTH_TARGET_FPS)
    } else {
        None
    };

    Recommendation {
        card,
        confidence,
        reasons,
        needs_clarity,
        needs_smoothness,
        suggested_upscale_model,
        suggested_interp_model,
        target_fps,
    }
}

/// 按内容提示挑一个「已验证」的超分模型：
/// - Auto 默认用实拍快速 2× `nomosuni-2x`（兼容面最广、最快）
/// - 指定「动漫」（含 3D 动画）用 `animevideov3-4x`（2D 动漫与 3D CG 实测都最好）
/// - 指定「实拍」用 `nomosuni-2x`（快速日常档；精修 `realplksr-webphoto-4x` 在界面里手动选）
///
/// 目标模型未就绪时回退到当前可用的。
pub fn suggest_upscale_model(catalog: &Catalog, hint: ContentHint) -> Option<String> {
    let verified = catalog.verified(ModelKind::Upscale);
    let by_id = |id: &str| verified.iter().find(|m| m.id == id).map(|m| m.id.clone());
    match hint {
        ContentHint::Anime => by_id("animevideov3-4x")
            .or_else(|| closing_anime(catalog))
            .or_else(|| verified.first().map(|m| m.id.clone())),
        ContentHint::LiveAction => by_id("nomosuni-2x")
            .or_else(|| by_id("realplksr-webphoto-4x"))
            .or_else(|| verified.first().map(|m| m.id.clone())),
        ContentHint::Auto => {
            by_id("nomosuni-2x").or_else(|| verified.first().map(|m| m.id.clone()))
        }
    }
}

fn closing_anime(catalog: &Catalog) -> Option<String> {
    catalog
        .verified(ModelKind::Upscale)
        .into_iter()
        .find(|m| m.id.contains("anime"))
        .map(|m| m.id.clone())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn media(w: u32, h: u32, fps: f64, bitrate: Option<u64>) -> MediaInfo {
        MediaInfo {
            path: "x.mp4".into(),
            width: w,
            height: h,
            fps,
            duration_secs: 60.0,
            video_codec: "h264".into(),
            pix_fmt: None,
            video_bitrate_bps: bitrate,
            nb_frames: None,
            has_audio: true,
            audio_codec: Some("aac".into()),
            container: Some("mp4".into()),
            size_bytes: None,
        }
    }

    #[test]
    fn low_res_30fps_recommends_both() {
        let c = Catalog::builtin().unwrap();
        let r = recommend(&media(1280, 720, 30.0, None), ContentHint::Auto, &c);
        assert_eq!(r.card, Card::Both);
        assert!(r.needs_clarity && r.needs_smoothness);
        assert_eq!(r.suggested_upscale_model.as_deref(), Some("nomosuni-2x"));
        assert_eq!(r.suggested_interp_model.as_deref(), Some("rife-4.26"));
        assert_eq!(r.target_fps, Some(60.0));
    }

    #[test]
    fn hd_30_no_low_bitrate_recommends_smoothness_only() {
        let c = Catalog::builtin().unwrap();
        let r = recommend(
            &media(1920, 1080, 30.0, Some(8_000_000)),
            ContentHint::Auto,
            &c,
        );
        assert_eq!(r.card, Card::Smoothness);
        assert!(!r.needs_clarity && r.needs_smoothness);
        assert!(r.suggested_upscale_model.is_none());
    }

    #[test]
    fn hd_low_bitrate_needs_clarity() {
        let c = Catalog::builtin().unwrap();
        let r = recommend(
            &media(1920, 1080, 60.0, Some(1_800_000)),
            ContentHint::Auto,
            &c,
        );
        assert_eq!(r.card, Card::Clarity);
        assert!(r.needs_clarity && !r.needs_smoothness);
    }

    #[test]
    fn uhd_60_falls_back_to_clarity_with_low_confidence() {
        let c = Catalog::builtin().unwrap();
        let r = recommend(
            &media(3840, 2160, 60.0, Some(20_000_000)),
            ContentHint::Auto,
            &c,
        );
        assert_eq!(r.card, Card::Clarity);
        assert!(!r.needs_clarity && !r.needs_smoothness);
        assert!(r.confidence < 0.5);
        assert!(r.suggested_upscale_model.is_none());
    }

    #[test]
    fn live_action_uses_verified_live_model_and_anime_uses_anime_model() {
        let c = Catalog::builtin().unwrap();
        let r = recommend(&media(640, 360, 24.0, None), ContentHint::LiveAction, &c);
        // 实拍默认给快速档 nomosuni-2x；实拍精修 4×（realplksr-webphoto-4x）可在界面里手动选
        assert_eq!(r.suggested_upscale_model.as_deref(), Some("nomosuni-2x"));
        // 24/25/30 帧统一推荐补到 60 帧（真实 RIFE 非整数倍），理由与实际输出帧率一致
        assert_eq!(r.target_fps, Some(60.0));
        assert!(
            r.reasons.iter().any(|s| s.contains("补到每秒 60 帧")),
            "{:?}",
            r.reasons
        );
        assert_eq!(
            suggest_upscale_model(&c, ContentHint::LiveAction).as_deref(),
            Some("nomosuni-2x")
        );
        assert_eq!(
            suggest_upscale_model(&c, ContentHint::Anime).as_deref(),
            Some("animevideov3-4x")
        );
        assert_eq!(
            suggest_upscale_model(&c, ContentHint::Auto).as_deref(),
            Some("nomosuni-2x")
        );
    }

    #[test]
    fn recommend_never_suggests_pending_models() {
        let c = Catalog::builtin().unwrap();
        for hint in [
            ContentHint::Auto,
            ContentHint::Anime,
            ContentHint::LiveAction,
        ] {
            let r = recommend(&media(720, 480, 24.0, None), hint, &c);
            for id in [&r.suggested_upscale_model, &r.suggested_interp_model]
                .into_iter()
                .flatten()
            {
                assert!(c.get(id).unwrap().is_ready(), "{id} 未验证却被推荐");
            }
        }
    }
}
