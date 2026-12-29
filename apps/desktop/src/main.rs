#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

use base64::Engine as _;
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter, Manager, State};

use dxvideo_core::{
    builtin_presets, paths, recommend, suggest_upscale_model, AudioMode, Card, Catalog,
    ContentHint, MediaInfo, Performance, Preset, PresetStore, Quality, Settings, TaskStatus,
    TaskStore,
};
use dxvideo_engine::{
    encoder_display_zh, probe, resolve_output_path, resolve_video_encoder, run_pipeline, Control,
    EngineError, InterpModelConfig, PipelineJob, Progress, RunPaths, RunSummary,
    UpscaleModelConfig,
};
use dxvideo_inference::{ensure_model, model_status, ModelFileState};

/* ============================================================
状态
============================================================ */

struct RunHandle {
    control: Control,
}

struct AppState {
    catalog: Catalog,
    settings: Mutex<Settings>,
    presets: Mutex<PresetStore>,
    tasks: Mutex<TaskStore>,
    running: Mutex<Option<RunHandle>>,
}

impl AppState {
    fn load() -> Result<Self, String> {
        paths::migrate_legacy_data();
        let catalog = Catalog::builtin().map_err(|e| e.to_string())?;
        let _ = std::fs::create_dir_all(paths::data_dir());
        let settings = Settings::load(&paths::settings_path()).unwrap_or_default();
        let presets = PresetStore::load(&paths::presets_path()).unwrap_or_default();
        let tasks = TaskStore::load(&paths::tasks_path()).unwrap_or_default();
        Ok(Self {
            catalog,
            settings: Mutex::new(settings),
            presets: Mutex::new(presets),
            tasks: Mutex::new(tasks),
            running: Mutex::new(None),
        })
    }
}

/// 每次请求按当前设置解析运行环境（路径），开发时可用环境变量覆盖。
struct Ctx {
    models_dir: PathBuf,
    ffmpeg: PathBuf,
    ffprobe: PathBuf,
    runtime_dll: PathBuf,
    worker_exe: PathBuf,
    device_id: i32,
}

/// 环境变量路径：新名字 `DXVIDEO_*` 优先，兼容旧 `10VE_*`。
fn env_path(key: &str) -> Option<PathBuf> {
    let legacy = key
        .strip_prefix("DXVIDEO_")
        .map(|rest| format!("10VE_{rest}"))
        .unwrap_or_default();
    paths::env_compat(key, &legacy).map(PathBuf::from)
}

/// 依次在：环境变量 → 设置 → exe 同目录 → exe 同目录下的 ffmpeg/ → 常见安装位置 中查找可执行文件；
/// 都找不到就用裸名字走 PATH。
fn locate_tool(
    name: &str,
    env_key: &str,
    from_settings: Option<String>,
    exe_dir: &Path,
) -> PathBuf {
    if let Some(p) = env_path(env_key) {
        return p;
    }
    if let Some(s) = from_settings {
        let t = s.trim().to_string();
        if !t.is_empty() {
            return PathBuf::from(t);
        }
    }
    let file = format!("{name}.exe");
    let mut candidates = vec![exe_dir.join(&file), exe_dir.join("ffmpeg").join(&file)];
    if let Ok(pf) = std::env::var("ProgramFiles") {
        candidates.push(Path::new(&pf).join("FFmpeg").join("bin").join(&file));
        candidates.push(Path::new(&pf).join("FFmpeg").join(&file));
    }
    if let Ok(pf86) = std::env::var("ProgramFiles(x86)") {
        candidates.push(Path::new(&pf86).join("FFmpeg").join("bin").join(&file));
        candidates.push(Path::new(&pf86).join("FFmpeg").join(&file));
    }
    for dir in ["C:/ffmpeg/bin", "C:/ffmpeg"] {
        candidates.push(Path::new(dir).join(&file));
    }
    for c in candidates {
        if c.is_file() {
            return c;
        }
    }
    PathBuf::from(name)
}

impl Ctx {
    fn resolve(settings: &Settings) -> Self {
        let exe_dir = std::env::current_exe()
            .ok()
            .and_then(|p| p.parent().map(Path::to_path_buf))
            .unwrap_or_else(|| PathBuf::from("."));

        let bundled_models = exe_dir.join("models");
        let models_dir = env_path("DXVIDEO_MODELS_DIR")
            .or_else(|| {
                settings
                    .models_dir
                    .as_ref()
                    .map(|s| s.trim())
                    .filter(|s| !s.is_empty())
                    .map(PathBuf::from)
            })
            .or_else(|| {
                if bundled_models.is_dir() {
                    Some(bundled_models)
                } else {
                    None
                }
            })
            .unwrap_or_else(paths::models_dir);

        let ffmpeg = locate_tool(
            "ffmpeg",
            "DXVIDEO_FFMPEG",
            settings.ffmpeg_path.clone(),
            &exe_dir,
        );
        let ffprobe = locate_tool(
            "ffprobe",
            "DXVIDEO_FFPROBE",
            settings.ffprobe_path.clone(),
            &exe_dir,
        );

        let bundled_runtime = exe_dir.join("onnxruntime.dll");
        let runtime_dll = settings
            .runtime_dll
            .as_ref()
            .map(|s| s.trim())
            .filter(|s| !s.is_empty())
            .map(PathBuf::from)
            .or_else(|| env_path("DXVIDEO_ORT_DLL"))
            .or_else(|| {
                if bundled_runtime.is_file() {
                    Some(bundled_runtime)
                } else {
                    None
                }
            })
            .unwrap_or_else(|| paths::runtime_dir().join("onnxruntime.dll"));

        let bundled_worker = exe_dir.join("dxvideo-worker.exe");
        let worker_exe = env_path("DXVIDEO_WORKER")
            .or_else(|| {
                if bundled_worker.is_file() {
                    Some(bundled_worker)
                } else {
                    None
                }
            })
            .unwrap_or_else(|| exe_dir.join("dxvideo-worker.exe"));

        Self {
            models_dir,
            ffmpeg,
            ffprobe,
            runtime_dll,
            worker_exe,
            device_id: settings.device_id,
        }
    }
}

/* ============================================================
给前端的 DTO（统一 camelCase）
============================================================ */

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct BuiltinPresetView {
    id: String,
    card: String,
    name: String,
    description: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct UserPresetView {
    id: String,
    name: String,
    card: String,
    upscale_model: String,
    interp_model: String,
    quality: String,
    speed: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ModelView {
    id: String,
    kind: String,
    name: String,
    orig_name: Option<String>,
    role: String,
    scale: Option<u32>,
    ready: bool,
    state: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct RecentView {
    id: String,
    input_name: String,
    input_path: String,
    output_path: String,
    output_name: String,
    updated_at: u64,
    /// 输出视频的一帧缩略图（data URL）；文件不在或读取失败时为空串。
    thumb: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct EncoderView {
    resolved: String,
    label: String,
    hardware: bool,
    inference_label: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct SettingsView {
    quality: String,
    speed: String,
    output_dir: Option<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Bootstrap {
    version: String,
    settings: SettingsView,
    builtin_presets: Vec<BuiltinPresetView>,
    user_presets: Vec<UserPresetView>,
    models: Vec<ModelView>,
    recent: Vec<RecentView>,
    encoder: EncoderView,
    models_dir: String,
    /// 命令行 / 环境变量带来的待打开文件（“打开方式”或把视频拖到 exe 上时使用）。
    startup_file: Option<String>,
}

/// 取命令行第一个存在的文件，或 `DXVIDEO_OPEN_FILE` 指定的文件。
fn startup_file() -> Option<String> {
    if let Some(v) = paths::env_compat("DXVIDEO_OPEN_FILE", "10VE_OPEN_FILE") {
        let p = v.trim().trim_matches('"').to_string();
        if !p.is_empty() && Path::new(&p).is_file() {
            return Some(p);
        }
    }
    std::env::args()
        .skip(1)
        .map(|a| a.trim().trim_matches('"').to_string())
        .find(|a| !a.starts_with('-') && Path::new(a).is_file())
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct RecommendationView {
    card: String,
    confidence: f32,
    reasons: Vec<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct VideoView {
    path: String,
    name: String,
    width: u32,
    height: u32,
    fps: f64,
    duration_secs: f64,
    duration_text: String,
    meta: String,
    has_audio: bool,
    size_bytes: Option<u64>,
    thumb: String,
    recommendation: RecommendationView,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct CompareView {
    before: String,
    after: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct StartRequest {
    input: String,
    card: String,
    #[serde(default = "default_auto")]
    upscale_model: String,
    #[serde(default = "default_auto")]
    interp_model: String,
    #[serde(default = "default_quality")]
    quality: String,
    #[serde(default = "default_speed")]
    speed: String,
    #[serde(default)]
    output_dir: Option<String>,
    #[serde(default)]
    preset_id: Option<String>,
    /// true = 只处理一小段用于“先看效果”，不保存到最近处理。
    #[serde(default)]
    preview: bool,
    /// 预览起点（秒），默认 0。
    #[serde(default)]
    start_secs: Option<f64>,
    /// 预览时长（秒），默认 2。
    #[serde(default)]
    duration_secs: Option<f64>,
    /// 超采样输出倍率：最终输出相对输入的倍率（如 4× 模型传 2 = 先 4× 再缩到 2×）；
    /// None = 与模型倍率相同。必须能整除模型倍率。
    #[serde(default)]
    out_scale: Option<u32>,
}

fn default_auto() -> String {
    "auto".into()
}
fn default_quality() -> String {
    "high".into()
}
fn default_speed() -> String {
    "auto".into()
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct StartResponse {
    task_id: String,
    output_path: String,
    output_name: String,
    preview: bool,
}

#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
struct RunDoneView {
    output_path: String,
    output_name: String,
    output_width: usize,
    output_height: usize,
    output_fps: f64,
    output_frames: u64,
    input_frames: u64,
    elapsed_secs: f64,
    video_encoder: String,
    video_encoder_label: String,
    hardware_encode: bool,
    scene_cuts: u64,
    worker_restarts: u32,
}

#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
struct RunErrorView {
    message: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SettingsPatch {
    quality: Option<String>,
    speed: Option<String>,
    /// 空字符串表示“改回与原视频同目录”。
    output_dir: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SavePresetRequest {
    name: String,
    card: String,
    upscale_model: String,
    interp_model: String,
    quality: String,
    speed: String,
}

/* ============================================================
小工具
============================================================ */

fn card_from_str(s: &str) -> Result<Card, String> {
    match s {
        "clarity" | "clear" => Ok(Card::Clarity),
        "smoothness" | "smooth" => Ok(Card::Smoothness),
        "both" => Ok(Card::Both),
        _ => Err(format!("未知的处理方式：{s}")),
    }
}

fn card_str(card: Card) -> &'static str {
    match card {
        Card::Clarity => "clarity",
        Card::Smoothness => "smoothness",
        Card::Both => "both",
    }
}

fn card_suffix(card: Card) -> &'static str {
    match card {
        Card::Clarity => "_clear",
        Card::Smoothness => "_smooth",
        Card::Both => "_enhanced",
    }
}

fn quality_from_str(s: &str) -> Result<Quality, String> {
    match s {
        "standard" => Ok(Quality::Standard),
        "high" => Ok(Quality::High),
        "max" => Ok(Quality::Max),
        _ => Err(format!("未知的输出质量：{s}")),
    }
}

fn quality_str(q: Quality) -> &'static str {
    match q {
        Quality::Standard => "standard",
        Quality::High => "high",
        Quality::Max => "max",
    }
}

fn quality_from_crf(crf: u8) -> &'static str {
    if crf >= 22 {
        "standard"
    } else if crf <= 15 {
        "max"
    } else {
        "high"
    }
}

fn performance_from_str(s: &str) -> Result<Performance, String> {
    match s {
        "auto" => Ok(Performance::Auto),
        "faster" => Ok(Performance::Faster),
        "better" => Ok(Performance::Better),
        _ => Err(format!("未知的处理速度：{s}")),
    }
}

fn speed_from_performance(p: Performance) -> &'static str {
    match p {
        Performance::Auto => "auto",
        Performance::Faster => "faster",
        Performance::Better => "better",
    }
}

/// 界面“处理速度”到编码速度档的映射。
fn encoder_preset_for_speed(speed: &str) -> Result<&'static str, String> {
    match speed {
        "auto" => Ok("veryfast"),
        "faster" => Ok("superfast"),
        "better" => Ok("medium"),
        _ => Err(format!("未知的处理速度：{speed}")),
    }
}

fn speed_from_encoder_preset(preset: &str) -> &'static str {
    match preset {
        "ultrafast" | "superfast" => "faster",
        "medium" | "slow" | "slower" | "veryslow" => "better",
        _ => "auto",
    }
}

fn file_name_of(path: &str) -> String {
    Path::new(path)
        .file_name()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| path.to_string())
}

fn now_millis() -> u128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0)
}

fn settings_view(s: &Settings) -> SettingsView {
    SettingsView {
        quality: quality_str(s.quality).into(),
        speed: speed_from_performance(s.performance).into(),
        output_dir: s.output_dir.clone().filter(|p| !p.trim().is_empty()),
    }
}

fn user_preset_views(presets: &PresetStore) -> Vec<UserPresetView> {
    presets
        .presets
        .iter()
        .map(|p| UserPresetView {
            id: p.id.clone(),
            name: p.name.clone(),
            card: p.card.map(card_str).map(str::to_string).unwrap_or_else(|| {
                // 兼容：没有 card 的老预设按是否含放大/补帧推断
                match (p.upscale_model.is_some(), p.interp_model.is_some()) {
                    (true, true) => "both".into(),
                    (false, true) => "smoothness".into(),
                    _ => "clarity".into(),
                }
            }),
            upscale_model: p.upscale_model.clone().unwrap_or_else(default_auto),
            interp_model: p.interp_model.clone().unwrap_or_else(default_auto),
            quality: quality_from_crf(p.crf).into(),
            speed: speed_from_encoder_preset(&p.encoder_preset).into(),
        })
        .collect()
}

fn model_state_str(state: ModelFileState) -> &'static str {
    match state {
        ModelFileState::Ready => "ready",
        ModelFileState::Missing => "missing",
        ModelFileState::Corrupt => "corrupt",
        ModelFileState::NotReady => "pending",
    }
}

/// 只放行这一个文件给 WebView 的 <video> 播放（资源协议），不做全局放开。
fn allow_asset(app: &AppHandle, path: &str) {
    if !path.is_empty() {
        let _ = app.asset_protocol_scope().allow_file(Path::new(path));
    }
}

fn hide_console(cmd: &mut Command) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
}

/// 用 ffmpeg 从视频里截一帧缩放成 JPEG，返回 data URL；失败返回 Err。
fn extract_frame_data_url(
    ffmpeg: &Path,
    input: &str,
    time_secs: f64,
    max_width: u32,
) -> Result<String, String> {
    let mut cmd = Command::new(ffmpeg);
    cmd.args(["-hide_banner", "-loglevel", "error", "-nostdin"]);
    if time_secs > 0.0 {
        cmd.arg("-ss").arg(format!("{time_secs:.3}"));
    }
    let scale_filter = format!("scale='min({max_width},iw)':-2");
    cmd.args(["-i"])
        .arg(input)
        .args(["-frames:v", "1", "-vf"])
        .arg(&scale_filter)
        .args(["-q:v", "3", "-f", "image2pipe", "-vcodec", "mjpeg", "-"]);
    cmd.stdin(std::process::Stdio::null());
    hide_console(&mut cmd);
    let out = cmd
        .output()
        .map_err(|e| format!("无法调用 ffmpeg 读取画面：{e}"))?;
    if !out.status.success() || out.stdout.is_empty() {
        return Err(format!(
            "读取画面失败：{}",
            String::from_utf8_lossy(&out.stderr).trim()
        ));
    }
    Ok(format!(
        "data:image/jpeg;base64,{}",
        base64::engine::general_purpose::STANDARD.encode(&out.stdout)
    ))
}

/// 取出最近完成的 3 条任务（拷出来，避免后面做 ffmpeg 时还拿着锁）。
fn recent_done_tasks(tasks: &TaskStore) -> Vec<dxvideo_core::Task> {
    tasks
        .recent(12)
        .into_iter()
        .filter(|t| t.status == TaskStatus::Done)
        .take(3)
        .cloned()
        .collect()
}

/// 最近处理记录的缩略图列表（按时间倒序，最多 3 条）。
fn build_recent_views(ffmpeg: &Path, rows: Vec<dxvideo_core::Task>) -> Vec<RecentView> {
    rows.into_iter()
        .map(|t| {
            let thumb = if Path::new(&t.output_path).is_file() {
                extract_frame_data_url(ffmpeg, &t.output_path, 0.5, 240)
                    .or_else(|_| extract_frame_data_url(ffmpeg, &t.output_path, 0.0, 240))
                    .unwrap_or_default()
            } else {
                String::new()
            };
            RecentView {
                id: t.id.clone(),
                input_name: file_name_of(&t.input_path),
                input_path: t.input_path.clone(),
                output_path: t.output_path.clone(),
                output_name: file_name_of(&t.output_path),
                updated_at: t.updated_at,
                thumb,
            }
        })
        .collect()
}

fn pick_time(duration: f64) -> f64 {
    if duration > 2.0 {
        1.0
    } else {
        0.0
    }
}

/* ============================================================
命令
============================================================ */

#[tauri::command]
async fn bootstrap(state: State<'_, AppState>) -> Result<Bootstrap, String> {
    let settings = state.settings.lock().unwrap().clone();
    let ctx = Ctx::resolve(&settings);

    let builtin_presets = [Card::Clarity, Card::Smoothness, Card::Both]
        .iter()
        .map(|&card| {
            let p = builtin_presets()
                .into_iter()
                .find(|p| p.card == Some(card))
                .expect("builtin preset per card");
            BuiltinPresetView {
                id: format!("builtin-{}", card_str(card)),
                card: card_str(card).into(),
                name: p.name,
                description: p.description,
            }
        })
        .collect();

    let models = state
        .catalog
        .models
        .iter()
        .map(|m| {
            let st = model_status(&ctx.models_dir, m);
            ModelView {
                id: m.id.clone(),
                kind: match m.kind {
                    dxvideo_core::ModelKind::Upscale => "upscale".into(),
                    dxvideo_core::ModelKind::Interp => "interp".into(),
                },
                name: m.name.clone(),
                orig_name: m.orig_name.clone(),
                role: m.role.clone(),
                scale: m.scale,
                ready: st.state == ModelFileState::Ready,
                state: model_state_str(st.state).into(),
            }
        })
        .collect();

    let recent = {
        let rows = recent_done_tasks(&state.tasks.lock().unwrap());
        build_recent_views(&ctx.ffmpeg, rows)
    };

    let resolved = resolve_video_encoder(&ctx.ffmpeg, "auto");
    let encoder = EncoderView {
        label: encoder_display_zh(&resolved).to_string(),
        hardware: resolved != "libx264",
        resolved,
        inference_label: "显卡（DirectML）".into(),
    };

    let presets = state.presets.lock().unwrap();
    Ok(Bootstrap {
        version: env!("CARGO_PKG_VERSION").into(),
        settings: settings_view(&settings),
        builtin_presets,
        user_presets: user_preset_views(&presets),
        models,
        recent,
        encoder,
        models_dir: ctx.models_dir.display().to_string(),
        startup_file: startup_file(),
    })
}

#[tauri::command]
async fn pick_video() -> Result<Option<String>, String> {
    let file = rfd::AsyncFileDialog::new()
        .set_title("选择视频")
        .add_filter(
            "视频",
            &[
                "mp4", "mov", "mkv", "avi", "webm", "m4v", "wmv", "flv", "ts", "mts", "3gp",
            ],
        )
        .add_filter("所有文件", &["*"])
        .pick_file()
        .await;
    Ok(file.map(|f| f.path().to_string_lossy().to_string()))
}

#[tauri::command]
async fn pick_folder(current: Option<String>) -> Result<Option<String>, String> {
    let mut dialog = rfd::AsyncFileDialog::new().set_title("选择保存位置");
    if let Some(dir) = current {
        let p = PathBuf::from(&dir);
        if p.is_dir() {
            dialog = dialog.set_directory(&p);
        }
    }
    let folder = dialog.pick_folder().await;
    Ok(folder.map(|f| f.path().to_string_lossy().to_string()))
}

#[tauri::command]
async fn probe_video(
    app: AppHandle,
    path: String,
    state: State<'_, AppState>,
) -> Result<VideoView, String> {
    let settings = state.settings.lock().unwrap().clone();
    let ctx = Ctx::resolve(&settings);
    if !Path::new(&path).is_file() {
        return Err("这个文件找不到了，可能被移动或删除了。".into());
    }
    allow_asset(&app, &path);
    let media: MediaInfo =
        probe(&ctx.ffprobe, Path::new(&path)).map_err(|e| e.user_message_zh())?;
    let rec = recommend(&media, ContentHint::Auto, &state.catalog);
    let thumb = extract_frame_data_url(&ctx.ffmpeg, &path, pick_time(media.duration_secs), 960)
        .unwrap_or_default();
    Ok(VideoView {
        name: file_name_of(&path),
        path,
        width: media.width,
        height: media.height,
        fps: media.fps,
        duration_secs: media.duration_secs,
        duration_text: media.duration_text(),
        meta: media.summary_zh(),
        has_audio: media.has_audio,
        size_bytes: media.size_bytes,
        thumb,
        recommendation: RecommendationView {
            card: card_str(rec.card).into(),
            confidence: rec.confidence,
            reasons: rec.reasons,
        },
    })
}

#[tauri::command]
async fn compare_images(
    input: String,
    output: String,
    time: f64,
    state: State<'_, AppState>,
) -> Result<CompareView, String> {
    let settings = state.settings.lock().unwrap().clone();
    let ctx = Ctx::resolve(&settings);
    let t = if time.is_finite() && time > 0.0 {
        time
    } else {
        0.0
    };
    let before = extract_frame_data_url(&ctx.ffmpeg, &input, t, 960)?;
    let after = extract_frame_data_url(&ctx.ffmpeg, &output, t, 960)?;
    Ok(CompareView { before, after })
}

#[tauri::command]
async fn preview_frame(
    path: String,
    time: f64,
    max_width: Option<u32>,
    state: State<'_, AppState>,
) -> Result<String, String> {
    let settings = state.settings.lock().unwrap().clone();
    let ctx = Ctx::resolve(&settings);
    let t = if time.is_finite() && time > 0.0 {
        time
    } else {
        0.0
    };
    let width = max_width.unwrap_or(960).clamp(64, 1920);
    extract_frame_data_url(&ctx.ffmpeg, &path, t, width)
}

#[tauri::command]
fn start_run(
    app: AppHandle,
    state: State<'_, AppState>,
    req: StartRequest,
) -> Result<StartResponse, String> {
    {
        let running = state.running.lock().unwrap();
        if running.is_some() {
            return Err("还有一个视频正在处理，等它结束或先取消。".into());
        }
    }

    let input = PathBuf::from(&req.input);
    if !input.is_file() {
        return Err("这个文件找不到了，可能被移动或删除了。".into());
    }

    let card = card_from_str(&req.card)?;
    let quality = quality_from_str(&req.quality)?;
    let encoder_preset = encoder_preset_for_speed(&req.speed)?;
    let performance = performance_from_str(&req.speed)?;

    let mut settings = state.settings.lock().unwrap().clone();
    let ctx = Ctx::resolve(&settings);

    let has_upscale = card != Card::Smoothness;
    let has_interp = card != Card::Clarity;

    let upscale = if has_upscale {
        let id = if req.upscale_model.trim().is_empty() || req.upscale_model == "auto" {
            suggest_upscale_model(&state.catalog, ContentHint::Auto)
                .ok_or_else(|| "没有可用的放大模型，请先在设置里检查模型文件。".to_string())?
        } else {
            req.upscale_model.clone()
        };
        let spec = state
            .catalog
            .get(&id)
            .map_err(|e| format!("找不到放大模型：{e}"))?;
        let path = ensure_model(&ctx.models_dir, spec).map_err(|e| {
            format!(
                "模型「{}」还没准备好（{}）。请确认模型文件在 {}。",
                spec.name,
                e,
                ctx.models_dir.display()
            )
        })?;
        Some(UpscaleModelConfig {
            id: spec.id.clone(),
            path,
            scale: spec.upscale_scale().map_err(|e| e.to_string())?,
            tile: spec.tile.unwrap_or(512),
            tile_pad: spec.tile_pad.unwrap_or(16),
        })
    } else {
        None
    };

    let interp = if has_interp {
        let id = if req.interp_model.trim().is_empty() || req.interp_model == "auto" {
            state
                .catalog
                .verified(dxvideo_core::ModelKind::Interp)
                .first()
                .map(|m| m.id.clone())
                .ok_or_else(|| "没有可用的补帧模型，请先在设置里检查模型文件。".to_string())?
        } else {
            req.interp_model.clone()
        };
        let spec = state
            .catalog
            .get(&id)
            .map_err(|e| format!("找不到补帧模型：{e}"))?;
        let path = ensure_model(&ctx.models_dir, spec).map_err(|e| {
            format!(
                "模型「{}」还没准备好（{}）。请确认模型文件在 {}。",
                spec.name,
                e,
                ctx.models_dir.display()
            )
        })?;
        Some(InterpModelConfig {
            id: spec.id.clone(),
            path,
            pad_multiple: spec.pad_multiple.unwrap_or(64),
            fps_multiplier: spec.fps_multiplier.unwrap_or(2),
        })
    } else {
        None
    };

    let out_dir = req
        .output_dir
        .clone()
        .filter(|s| !s.trim().is_empty())
        .or_else(|| settings.output_dir.clone().filter(|s| !s.trim().is_empty()))
        .map(PathBuf::from);
    if let Some(dir) = &out_dir {
        let _ = std::fs::create_dir_all(dir);
    }
    let is_preview = req.preview;
    let (output, trim_start, trim_duration) = if is_preview {
        let dir = paths::data_dir().join("preview");
        let _ = std::fs::create_dir_all(&dir);
        let out = dir.join("preview.mp4");
        let _ = std::fs::remove_file(&out);
        let start = req
            .start_secs
            .filter(|v| v.is_finite() && *v >= 0.0)
            .unwrap_or(0.0);
        let dur = req
            .duration_secs
            .filter(|v| v.is_finite() && *v > 0.0)
            .unwrap_or(2.0)
            .clamp(0.5, 10.0);
        (out, Some(start), Some(dur))
    } else {
        let out = resolve_output_path(&input, out_dir.as_deref(), card_suffix(card))
            .map_err(|e| e.to_string())?;
        (out, None, None)
    };

    let job = PipelineJob {
        input: input.clone(),
        output: output.clone(),
        upscale,
        interp,
        crf: quality.crf(),
        encoder_preset: encoder_preset.into(),
        video_encoder: "auto".into(),
        audio_mode: settings.audio_mode,
        scene_cut_threshold: 20.0,
        max_frames: None,
        trim_start,
        trim_duration,
        out_scale: req.out_scale,
    };
    job.validate().map_err(|e| format!("方案不合法：{e}"))?;

    // 记住这次选择，下次打开还是它
    settings.quality = quality;
    settings.performance = performance;
    let _ = settings.save(&paths::settings_path());
    if let Ok(mut guard) = state.settings.lock() {
        *guard = settings.clone();
    }

    let task_id = format!("task-{}", now_millis());
    if !is_preview {
        let mut task = dxvideo_core::Task::new(
            task_id.clone(),
            input.display().to_string(),
            output.display().to_string(),
            req.preset_id.clone().unwrap_or_else(|| "custom".into()),
        );
        task.status = TaskStatus::Running;
        let mut tasks = state.tasks.lock().unwrap();
        tasks.upsert(task);
        let _ = tasks.save(&paths::tasks_path());
    }

    let control = Control::new();
    {
        let mut running = state.running.lock().unwrap();
        *running = Some(RunHandle {
            control: control.clone(),
        });
    }

    let run_paths = RunPaths {
        ffmpeg: ctx.ffmpeg.clone(),
        ffprobe: ctx.ffprobe.clone(),
        worker_exe: ctx.worker_exe.clone(),
        runtime_dll: ctx.runtime_dll.clone(),
        device_id: ctx.device_id,
        request_timeout_secs: 180,
        max_worker_restarts: 2,
    };
    allow_asset(&app, &input.display().to_string());
    allow_asset(&app, &output.display().to_string());
    let app_for_thread = app.clone();
    let task_id_for_thread = task_id.clone();
    let control_for_thread = control.clone();
    std::thread::spawn(move || {
        let app_emit = app_for_thread.clone();
        let mut cb = |p: &Progress| {
            let _ = app_emit.emit("run-progress", p);
        };
        let result = run_pipeline(&job, &run_paths, &control_for_thread, &mut cb);

        // 清空当前任务句柄，允许立刻开始下一个
        {
            let st = app_for_thread.state::<AppState>();
            let mut running = st.running.lock().unwrap();
            *running = None;
        }

        match result {
            Ok(summary) => {
                if !is_preview {
                    finish_task(&app_for_thread, &task_id_for_thread, TaskStatus::Done, None);
                }
                let _ = app_for_thread.emit("run-done", done_view(&summary));
            }
            Err(EngineError::Cancelled) => {
                if !is_preview {
                    finish_task(
                        &app_for_thread,
                        &task_id_for_thread,
                        TaskStatus::Cancelled,
                        None,
                    );
                }
                let _ = app_for_thread.emit("run-cancelled", ());
            }
            Err(e) => {
                let msg = e.user_message_zh();
                if !is_preview {
                    finish_task(
                        &app_for_thread,
                        &task_id_for_thread,
                        TaskStatus::Failed,
                        Some(format!("{msg}（{e}）")),
                    );
                }
                let _ = app_for_thread.emit("run-error", RunErrorView { message: msg });
            }
        }
    });

    Ok(StartResponse {
        task_id,
        output_path: output.display().to_string(),
        output_name: file_name_of(&output.display().to_string()),
        preview: is_preview,
    })
}

fn finish_task(app: &AppHandle, task_id: &str, status: TaskStatus, error: Option<String>) {
    let st = app.state::<AppState>();
    let mut tasks = st.tasks.lock().unwrap();
    if let Some(t) = tasks.tasks.iter_mut().find(|t| t.id == task_id) {
        t.status = status;
        t.error = error;
        t.retryable = status == TaskStatus::Failed;
        t.touch();
    }
    let _ = tasks.save(&paths::tasks_path());
}

fn done_view(s: &RunSummary) -> RunDoneView {
    RunDoneView {
        output_path: s.output_path.clone(),
        output_name: file_name_of(&s.output_path),
        output_width: s.output_width,
        output_height: s.output_height,
        output_fps: s.output_fps,
        output_frames: s.output_frames,
        input_frames: s.input_frames,
        elapsed_secs: s.elapsed_secs,
        hardware_encode: s.video_encoder != "libx264",
        video_encoder_label: encoder_display_zh(&s.video_encoder).to_string(),
        video_encoder: s.video_encoder.clone(),
        scene_cuts: s.scene_cuts,
        worker_restarts: s.worker_restarts,
    }
}

#[tauri::command]
async fn recent(app: AppHandle, state: State<'_, AppState>) -> Result<Vec<RecentView>, String> {
    let settings = state.settings.lock().unwrap().clone();
    let ctx = Ctx::resolve(&settings);
    let rows = recent_done_tasks(&state.tasks.lock().unwrap());
    let views = build_recent_views(&ctx.ffmpeg, rows);
    for v in &views {
        allow_asset(&app, &v.input_path);
        allow_asset(&app, &v.output_path);
    }
    Ok(views)
}

/// 把用户目录替换成占位符，复制出去时不带用户名。
fn redact_path(p: &Path) -> String {
    let mut text = p.display().to_string();
    for key in ["USERPROFILE", "LOCALAPPDATA", "APPDATA"] {
        if let Ok(v) = std::env::var(key) {
            let v = v.trim().trim_end_matches('\\');
            if !v.is_empty() && text.to_lowercase().starts_with(&v.to_lowercase()) {
                text = format!("<用户目录>{}", &text[v.len()..]);
                break;
            }
        }
    }
    text
}

fn model_state_zh(state: ModelFileState) -> &'static str {
    match state {
        ModelFileState::Ready => "已就绪",
        ModelFileState::Missing => "缺少文件",
        ModelFileState::Corrupt => "文件损坏",
        ModelFileState::NotReady => "尚未提供",
    }
}

/// 脱敏后的诊断信息（“复制诊断信息”按钮用）。
#[tauri::command]
async fn diagnostics(state: State<'_, AppState>) -> Result<String, String> {
    let settings = state.settings.lock().unwrap().clone();
    let ctx = Ctx::resolve(&settings);
    let enc = resolve_video_encoder(&ctx.ffmpeg, "auto");
    let ffmpeg_ver = Command::new(&ctx.ffmpeg)
        .arg("-version")
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| {
            String::from_utf8_lossy(&o.stdout)
                .lines()
                .next()
                .unwrap_or("")
                .trim()
                .to_string()
        })
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "未检测到 ffmpeg".into());
    let ready: Vec<String> = state
        .catalog
        .models
        .iter()
        .filter(|m| m.is_ready())
        .map(|m| {
            let st = model_status(&ctx.models_dir, m);
            format!("{}（{}）", m.name, model_state_zh(st.state))
        })
        .collect();
    let pending = state
        .catalog
        .models
        .iter()
        .filter(|m| !m.is_ready())
        .count();
    let mut lines = vec![
        format!("DxVideo 诊断信息 · 版本 {}", env!("CARGO_PKG_VERSION")),
        format!("系统：{} {}", std::env::consts::OS, std::env::consts::ARCH),
        "推理：显卡（DirectML）".to_string(),
        format!("视频编码：{}（{}）", encoder_display_zh(&enc), enc),
        "导出格式：MP4".to_string(),
        format!("ffmpeg：{ffmpeg_ver}"),
        format!("模型：{}", ready.join("；")),
    ];
    if pending > 0 {
        lines.push(format!("另有 {pending} 个模型尚未提供"));
    }
    lines.push(format!("模型目录：{}", redact_path(&ctx.models_dir)));
    lines.push(format!("worker：{}", redact_path(&ctx.worker_exe)));
    Ok(lines.join("\n"))
}

#[tauri::command]
fn pause_run(state: State<'_, AppState>) -> Result<(), String> {
    let running = state.running.lock().unwrap();
    match running.as_ref() {
        Some(h) => {
            h.control.pause();
            Ok(())
        }
        None => Err("现在没有正在处理的任务。".into()),
    }
}

#[tauri::command]
fn resume_run(state: State<'_, AppState>) -> Result<(), String> {
    let running = state.running.lock().unwrap();
    match running.as_ref() {
        Some(h) => {
            h.control.resume();
            Ok(())
        }
        None => Err("现在没有正在处理的任务。".into()),
    }
}

#[tauri::command]
fn cancel_run(state: State<'_, AppState>) -> Result<(), String> {
    let running = state.running.lock().unwrap();
    if let Some(h) = running.as_ref() {
        h.control.cancel();
    }
    Ok(())
}

#[tauri::command]
fn update_settings(
    state: State<'_, AppState>,
    patch: SettingsPatch,
) -> Result<SettingsView, String> {
    let mut settings = state.settings.lock().unwrap();
    if let Some(q) = patch.quality.as_deref() {
        settings.quality = quality_from_str(q)?;
    }
    if let Some(sp) = patch.speed.as_deref() {
        settings.performance = performance_from_str(sp)?;
    }
    if let Some(dir) = patch.output_dir {
        let trimmed = dir.trim().to_string();
        settings.output_dir = if trimmed.is_empty() {
            None
        } else {
            Some(trimmed)
        };
    }
    settings
        .save(&paths::settings_path())
        .map_err(|e| format!("保存设置失败：{e}"))?;
    Ok(settings_view(&settings))
}

#[tauri::command]
fn save_preset(
    state: State<'_, AppState>,
    req: SavePresetRequest,
) -> Result<Vec<UserPresetView>, String> {
    let name = req.name.trim().to_string();
    if name.is_empty() {
        return Err("先给预设起个名字。".into());
    }
    let card = card_from_str(&req.card)?;
    let quality = quality_from_str(&req.quality)?;
    let encoder_preset = encoder_preset_for_speed(&req.speed)?;

    let builtin_names: Vec<String> = builtin_presets().into_iter().map(|p| p.name).collect();
    if builtin_names.iter().any(|n| n.eq_ignore_ascii_case(&name)) {
        return Err("已经有同名的预设了。".into());
    }

    let upscale_model = if card != Card::Smoothness {
        let id = if req.upscale_model.trim().is_empty() || req.upscale_model == "auto" {
            suggest_upscale_model(&state.catalog, ContentHint::Auto)
                .ok_or_else(|| "没有可用的放大模型。".to_string())?
        } else {
            req.upscale_model.clone()
        };
        Some(id)
    } else {
        None
    };
    let interp_model = if card != Card::Clarity {
        let id = if req.interp_model.trim().is_empty() || req.interp_model == "auto" {
            state
                .catalog
                .verified(dxvideo_core::ModelKind::Interp)
                .first()
                .map(|m| m.id.clone())
                .ok_or_else(|| "没有可用的补帧模型。".to_string())?
        } else {
            req.interp_model.clone()
        };
        Some(id)
    } else {
        None
    };

    let preset = Preset {
        schema: dxvideo_core::preset::PRESET_SCHEMA,
        id: format!("user-{}", now_millis()),
        name,
        description: String::new(),
        card: Some(card),
        upscale_model,
        interp_model,
        fps_multiplier: if card != Card::Clarity { 2 } else { 1 },
        crf: quality.crf(),
        encoder_preset: encoder_preset.into(),
        video_encoder: "auto".into(),
        container: "mp4".into(),
        output_suffix: card_suffix(card).into(),
        scene_cut_threshold: 20.0,
        tile_override: None,
        audio_mode: AudioMode::Copy,
    };

    let mut store = state.presets.lock().unwrap();
    store.upsert(preset, &state.catalog).map_err(|e| match e {
        dxvideo_core::CoreError::Validation(m) if m.contains("同名") => {
            "已经有同名的预设了。".into()
        }
        other => format!("保存预设失败：{other}"),
    })?;
    store
        .save(&paths::presets_path())
        .map_err(|e| format!("保存预设失败：{e}"))?;
    Ok(user_preset_views(&store))
}

#[tauri::command]
fn delete_preset(state: State<'_, AppState>, id: String) -> Result<Vec<UserPresetView>, String> {
    let mut store = state.presets.lock().unwrap();
    store
        .remove(&id)
        .map_err(|_| "这个预设已经不存在了。".to_string())?;
    store
        .save(&paths::presets_path())
        .map_err(|e| format!("保存预设失败：{e}"))?;
    Ok(user_preset_views(&store))
}

#[tauri::command]
fn open_in_folder(path: String) -> Result<(), String> {
    #[cfg(windows)]
    {
        let _ = Command::new("explorer")
            .arg(format!("/select,{}", path))
            .spawn()
            .map_err(|e| format!("无法打开文件夹：{e}"))?;
        Ok(())
    }
    #[cfg(not(windows))]
    {
        let parent = Path::new(&path)
            .parent()
            .map(|p| p.to_path_buf())
            .unwrap_or_else(|| PathBuf::from("."));
        Command::new("xdg-open")
            .arg(parent)
            .spawn()
            .map_err(|e| format!("无法打开文件夹：{e}"))?;
        Ok(())
    }
}

#[tauri::command]
fn open_path(path: String) -> Result<(), String> {
    #[cfg(windows)]
    {
        Command::new("explorer")
            .arg(&path)
            .spawn()
            .map_err(|e| format!("无法打开：{e}"))?;
        Ok(())
    }
    #[cfg(not(windows))]
    {
        Command::new("xdg-open")
            .arg(&path)
            .spawn()
            .map_err(|e| format!("无法打开：{e}"))?;
        Ok(())
    }
}

fn main() {
    tauri::Builder::default()
        .setup(|app| {
            let state = AppState::load()?;
            app.manage(state);
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            bootstrap,
            pick_video,
            pick_folder,
            probe_video,
            compare_images,
            preview_frame,
            diagnostics,
            recent,
            start_run,
            pause_run,
            resume_run,
            cancel_run,
            update_settings,
            save_preset,
            delete_preset,
            open_in_folder,
            open_path
        ])
        .run(tauri::generate_context!())
        .expect("error while running DxVideo");
}
