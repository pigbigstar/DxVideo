#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use base64::Engine as _;
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter, Manager, State};

use dxvideo_core::{
    builtin_presets, paths, recommend, suggest_upscale_model, AudioMode, Card, Catalog,
    ContentHint, MediaInfo, Performance, Preset, PresetStore, Quality, Settings, TaskStatus,
    TaskStore,
};
use dxvideo_engine::{
    downscale_rgb_to, encoder_display_zh, probe, resolve_output_path, resolve_video_encoder,
    run_pipeline, Control, EngineError, InterpModelConfig, PipelineJob, Progress, RunPaths,
    RunSummary, UpscaleModelConfig, MAX_OUTPUT_EDGE,
};
use dxvideo_inference::{ensure_model, ensure_upscale_variant, model_status, ModelFileState};
use dxvideo_worker::{InitRequest, UpscaleInit, WorkerClient, WorkerConfig};

/* ============================================================
状态
============================================================ */

struct RunHandle {
    control: Control,
}

/// 单帧预览用的常驻推理 worker（按模型配置复用；整段处理开始前会主动释放显存）。
struct PreviewWorker {
    key: String,
    client: WorkerClient,
}

/// 最近一次抽出的原片帧（同一帧换模型/改输出倍率时不必重新解码）。
struct PreviewCache {
    input: String,
    time_bits: u64,
    rgb: Vec<u8>,
}

#[derive(Default)]
struct PreviewState {
    worker: Option<PreviewWorker>,
    cache: Option<PreviewCache>,
    seq: u64,
}

struct AppState {
    catalog: Catalog,
    settings: Mutex<Settings>,
    presets: Mutex<PresetStore>,
    tasks: Mutex<TaskStore>,
    running: Mutex<Option<RunHandle>>,
    preview: Mutex<PreviewState>,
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
            preview: Mutex::new(PreviewState::default()),
        })
    }
}

/// 单帧预览任务的运行环境（从 Ctx 摘出来的路径，便于移进阻塞线程）。
#[derive(Clone)]
struct PreviewCtx {
    ffmpeg: PathBuf,
    ffprobe: PathBuf,
    runtime_dll: PathBuf,
    worker_exe: PathBuf,
    device_id: i32,
}

/// 单帧预览要用的放大模型。
#[derive(Clone)]
struct FrameModel {
    id: String,
    path: String,
    /// 模型原生倍率（展示给前端的 model_scale）。
    scale: usize,
    /// 实际推理倍率（模型倍率 ÷ 变体内置缩小倍率）。
    engine_scale: usize,
    tile: u32,
    tile_pad: u32,
}

/// compare_images 临时文件序号（避免同毫秒覆盖）。
static CMP_SEQ: AtomicU64 = AtomicU64::new(1);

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
    needs_clarity: bool,
    needs_smoothness: bool,
    suggested_upscale_model: Option<String>,
    suggested_interp_model: Option<String>,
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
    before_path: String,
    after_path: String,
}

/// 单帧预览请求：`upscale_model` 为 None 表示只取原片（补帧方案没有单帧增强）。
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct EnhanceFrameRequest {
    input: String,
    time: f64,
    #[serde(default)]
    upscale_model: Option<String>,
    #[serde(default)]
    out_scale: Option<u32>,
}

/// 单帧预览结果：原片 PNG、可选的高清化 PNG（都写到数据目录 preview/，通过资源协议显示）。
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct FrameView {
    before_path: String,
    after_path: Option<String>,
    in_width: u32,
    in_height: u32,
    out_width: u32,
    out_height: u32,
    frame_index: u64,
    time: f64,
    model: Option<String>,
    model_scale: u32,
    out_scale: u32,
    elapsed_ms: u64,
    seq: u64,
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
    /// 超采样输出倍率：最终输出相对输入的倍率（如 4× 模型传 3 = 先 4× 再缩到 3× 4K，
    /// 传 2 = 缩到 2×）；None = 与模型倍率相同。
    #[serde(default)]
    out_scale: Option<u32>,
    /// 补帧目标帧率（当前界面固定 60）；None = 按模型默认 2×。
    #[serde(default)]
    target_fps: Option<f64>,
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

/// 用 ffmpeg 抽出指定时间的一帧原始 RGB24 像素（不经 JPEG，供单帧推理使用）。
fn extract_frame_rgb(
    ffmpeg: &Path,
    input: &str,
    time_secs: f64,
    width: usize,
    height: usize,
) -> Result<Vec<u8>, String> {
    let mut cmd = Command::new(ffmpeg);
    cmd.args(["-hide_banner", "-loglevel", "error", "-nostdin"]);
    if time_secs > 0.0 {
        cmd.arg("-ss").arg(format!("{time_secs:.6}"));
    }
    cmd.arg("-i")
        .arg(input)
        .args([
            "-map",
            "0:v:0",
            "-an",
            "-sn",
            "-dn",
            "-frames:v",
            "1",
            "-f",
            "rawvideo",
            "-pix_fmt",
            "rgb24",
            "pipe:1",
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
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
    let expect = width
        .checked_mul(height)
        .and_then(|n| n.checked_mul(3))
        .ok_or_else(|| "画面尺寸过大。".to_string())?;
    if out.stdout.len() != expect {
        return Err(format!(
            "读取画面尺寸异常：期望 {width}×{height}（{expect} 字节），实际 {} 字节",
            out.stdout.len()
        ));
    }
    Ok(out.stdout)
}

/// 把 RGB24 像素无损写成 PNG（jpg 会再压一次，对比就不真实了）。
fn write_png_from_rgb(
    ffmpeg: &Path,
    rgb: &[u8],
    width: usize,
    height: usize,
    out: &Path,
) -> Result<(), String> {
    let mut cmd = Command::new(ffmpeg);
    cmd.args([
        "-hide_banner",
        "-loglevel",
        "error",
        "-nostdin",
        "-y",
        "-f",
        "rawvideo",
        "-pix_fmt",
        "rgb24",
        "-s",
    ])
    .arg(format!("{width}x{height}"))
    .args([
        "-i",
        "pipe:0",
        "-frames:v",
        "1",
        "-c:v",
        "png",
        "-compression_level",
        "3",
        "-update",
        "1",
    ])
    .arg(out)
    .stdin(Stdio::piped())
    .stdout(Stdio::null())
    .stderr(Stdio::piped());
    hide_console(&mut cmd);
    let mut child = cmd
        .spawn()
        .map_err(|e| format!("无法调用 ffmpeg 写出画面：{e}"))?;
    if let Some(mut stdin) = child.stdin.take() {
        if let Err(e) = stdin.write_all(rgb) {
            let _ = child.kill();
            return Err(format!("写出画面失败：{e}"));
        }
    }
    let out = child
        .wait_with_output()
        .map_err(|e| format!("写出画面失败：{e}"))?;
    if !out.status.success() {
        return Err(format!(
            "写出画面失败：{}",
            String::from_utf8_lossy(&out.stderr).trim()
        ));
    }
    Ok(())
}

/// 把视频指定时间的一帧直接写成 PNG 文件（整个视频对比的回退模式使用）。
fn extract_frame_png_file(
    ffmpeg: &Path,
    input: &str,
    time_secs: f64,
    out: &Path,
) -> Result<(), String> {
    let mut cmd = Command::new(ffmpeg);
    cmd.args(["-hide_banner", "-loglevel", "error", "-nostdin", "-y"]);
    if time_secs > 0.0 {
        cmd.arg("-ss").arg(format!("{time_secs:.6}"));
    }
    cmd.arg("-i")
        .arg(input)
        .args([
            "-map",
            "0:v:0",
            "-frames:v",
            "1",
            "-c:v",
            "png",
            "-compression_level",
            "3",
            "-update",
            "1",
        ])
        .arg(out)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped());
    hide_console(&mut cmd);
    let o = cmd
        .output()
        .map_err(|e| format!("无法调用 ffmpeg 读取画面：{e}"))?;
    if !o.status.success() || !out.is_file() {
        return Err(format!(
            "读取画面失败：{}",
            String::from_utf8_lossy(&o.stderr).trim()
        ));
    }
    Ok(())
}

/// 清掉 preview 目录下某个前缀的旧 PNG（只保留本次生成的）。
fn clear_preview_pngs(dir: &Path, prefix: &str) {
    if let Ok(rd) = std::fs::read_dir(dir) {
        for entry in rd.flatten() {
            let name = entry.file_name();
            let Some(name) = name.to_str() else { continue };
            if name.starts_with(prefix) && name.ends_with(".png") {
                let _ = std::fs::remove_file(entry.path());
            }
        }
    }
}

/// 取出最近完成的 3 条任务（拷出来，避免后面做 ffmpeg 时还拿着锁）。
fn recent_done_tasks(tasks: &TaskStore) -> Vec<dxvideo_core::Task> {
    tasks
        .recent(12)
        .into_iter()
        .filter(|t| t.status == TaskStatus::Done && Path::new(&t.output_path).is_file())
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
            needs_clarity: rec.needs_clarity,
            needs_smoothness: rec.needs_smoothness,
            suggested_upscale_model: rec.suggested_upscale_model,
            suggested_interp_model: rec.suggested_interp_model,
        },
    })
}

#[tauri::command]
async fn compare_images(
    app: AppHandle,
    input: String,
    output: String,
    time: f64,
    in_fps: Option<f64>,
    out_fps: Option<f64>,
    state: State<'_, AppState>,
) -> Result<CompareView, String> {
    let settings = state.settings.lock().unwrap().clone();
    let ctx = Ctx::resolve(&settings);
    let pctx = PreviewCtx {
        ffmpeg: ctx.ffmpeg.clone(),
        ffprobe: ctx.ffprobe.clone(),
        runtime_dll: ctx.runtime_dll.clone(),
        worker_exe: ctx.worker_exe.clone(),
        device_id: ctx.device_id,
    };
    tauri::async_runtime::spawn_blocking(move || {
        compare_images_blocking(&app, &pctx, &input, &output, time, in_fps, out_fps)
    })
    .await
    .map_err(|e| format!("读取对比画面失败：{e}"))?
}

/// 整段视频对比的回退模式（界面放不了视频时用）：两侧都出无损 PNG，并按帧号对齐，
/// 避免补帧后“同一时刻”取到的其实是插值帧。
fn compare_images_blocking(
    app: &AppHandle,
    ctx: &PreviewCtx,
    input: &str,
    output: &str,
    time: f64,
    in_fps: Option<f64>,
    out_fps: Option<f64>,
) -> Result<CompareView, String> {
    let t = if time.is_finite() && time > 0.0 {
        time
    } else {
        0.0
    };
    let snap = |fps: Option<f64>| -> f64 {
        match fps {
            Some(f) if f.is_finite() && f > 0.0 => t.mul_add(f, 0.0).round() / f,
            _ => t,
        }
    };
    let dir = paths::data_dir().join("preview");
    std::fs::create_dir_all(&dir).map_err(|e| format!("无法创建预览目录：{e}"))?;
    clear_preview_pngs(&dir, "cmp_");
    let seq = CMP_SEQ.fetch_add(1, Ordering::Relaxed);
    let before = dir.join(format!("cmp_{seq}_before.png"));
    let after = dir.join(format!("cmp_{seq}_after.png"));
    extract_frame_png_file(&ctx.ffmpeg, input, snap(in_fps), &before)?;
    extract_frame_png_file(&ctx.ffmpeg, output, snap(out_fps), &after)?;
    allow_asset(app, &before.display().to_string());
    allow_asset(app, &after.display().to_string());
    Ok(CompareView {
        before_path: before.display().to_string(),
        after_path: after.display().to_string(),
    })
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

/// 单帧预览：抽一帧原片（无损 PNG），可选按当前放大模型/输出倍率只高清化这一帧。
#[tauri::command]
async fn enhance_frame(
    app: AppHandle,
    state: State<'_, AppState>,
    req: EnhanceFrameRequest,
) -> Result<FrameView, String> {
    let settings = state.settings.lock().unwrap().clone();
    let ctx = Ctx::resolve(&settings);
    if !Path::new(&req.input).is_file() {
        return Err("这个文件找不到了，可能被移动或删除了。".into());
    }
    let model = if let Some(wanted) = req.upscale_model.as_deref() {
        let id = if wanted.trim().is_empty() || wanted == "auto" {
            suggest_upscale_model(&state.catalog, ContentHint::Auto)
                .ok_or_else(|| "没有可用的放大模型，请先在设置里检查模型文件。".to_string())?
        } else {
            wanted.to_string()
        };
        let spec = state
            .catalog
            .get(&id)
            .map_err(|e| format!("找不到放大模型：{e}"))?;
        let scale = spec.upscale_scale().map_err(|e| e.to_string())?;
        let downscale = match req.out_scale {
            Some(t) if t >= 1 && scale % t == 0 => scale / t,
            _ => 1,
        };
        let (path, variant_downscale) = ensure_upscale_variant(&ctx.models_dir, spec, downscale)
            .map_err(|e| {
                format!(
                    "模型「{}」还没准备好（{}）。请确认模型文件在 {}。",
                    spec.name,
                    e,
                    ctx.models_dir.display()
                )
            })?;
        Some(FrameModel {
            id: spec.id.clone(),
            path: path.to_string_lossy().into_owned(),
            scale: scale as usize,
            engine_scale: (scale / variant_downscale.max(1)) as usize,
            tile: spec.tile.unwrap_or(512),
            tile_pad: spec.tile_pad.unwrap_or(16),
        })
    } else {
        None
    };
    let pctx = PreviewCtx {
        ffmpeg: ctx.ffmpeg.clone(),
        ffprobe: ctx.ffprobe.clone(),
        runtime_dll: ctx.runtime_dll.clone(),
        worker_exe: ctx.worker_exe.clone(),
        device_id: ctx.device_id,
    };
    tauri::async_runtime::spawn_blocking(move || enhance_frame_blocking(&app, &pctx, &req, model))
        .await
        .map_err(|e| format!("单帧处理失败：{e}"))?
}

fn enhance_frame_blocking(
    app: &AppHandle,
    ctx: &PreviewCtx,
    req: &EnhanceFrameRequest,
    model: Option<FrameModel>,
) -> Result<FrameView, String> {
    let started = Instant::now();
    let media = probe(&ctx.ffprobe, Path::new(&req.input)).map_err(|e| e.user_message_zh())?;
    let w = media.width as usize;
    let h = media.height as usize;
    if w == 0 || h == 0 {
        return Err("读不到画面尺寸。".into());
    }
    let mut t = if req.time.is_finite() && req.time > 0.0 {
        req.time
    } else {
        0.0
    };
    if media.duration_secs > 0.0 {
        t = t.min((media.duration_secs - 1e-3).max(0.0));
    }
    let frame_index = (t * media.fps).round().max(0.0) as u64;

    // 先校验输出倍率与尺寸上限，避免白算一帧
    let out_scale = match &model {
        Some(m) => {
            let es = m.engine_scale.max(1);
            let os = match req.out_scale {
                Some(s) if s >= 1 && (s as usize) <= es => s as usize,
                Some(_) => return Err("输出倍率不合法：不能超过模型实际输出倍率。".into()),
                None => es,
            };
            let (ow, oh) = (w * os, h * os);
            if ow > MAX_OUTPUT_EDGE || oh > MAX_OUTPUT_EDGE {
                return Err(format!(
                    "输出尺寸 {ow}×{oh} 超过硬件编码上限（最长边 {MAX_OUTPUT_EDGE} 像素）；请改用「4K（3× 超采样）」或更小倍率的模型"
                ));
            }
            os
        }
        None => 1,
    };

    let dir = paths::data_dir().join("preview");
    std::fs::create_dir_all(&dir).map_err(|e| format!("无法创建预览目录：{e}"))?;

    let st = app.state::<AppState>();
    let mut guard = st
        .preview
        .lock()
        .map_err(|_| "预览状态异常，请重试。".to_string())?;
    let PreviewState { worker, cache, seq } = &mut *guard;

    // 同一帧复用解码结果；帧变了才重新抽原始像素
    let hit = matches!(
        cache.as_ref(),
        Some(c) if c.input == req.input && c.time_bits == t.to_bits()
    );
    if !hit {
        let rgb = extract_frame_rgb(&ctx.ffmpeg, &req.input, t, w, h)?;
        *cache = Some(PreviewCache {
            input: req.input.clone(),
            time_bits: t.to_bits(),
            rgb,
        });
    }
    let rgb = &cache.as_ref().expect("刚填过缓存").rgb;

    *seq += 1;
    let cur = *seq;
    clear_preview_pngs(&dir, "frame_");
    let before = dir.join(format!("frame_{cur}_before.png"));
    write_png_from_rgb(&ctx.ffmpeg, rgb, w, h, &before)?;

    let mut after_path: Option<String> = None;
    let mut out_w = media.width;
    let mut out_h = media.height;
    let mut model_id: Option<String> = None;
    let mut model_scale = 1u32;

    if let Some(m) = &model {
        let key = format!(
            "{}|{}|{}|{}|{}|{}|{}",
            ctx.worker_exe.display(),
            ctx.runtime_dll.display(),
            ctx.device_id,
            m.path,
            m.engine_scale,
            m.tile,
            m.tile_pad
        );
        let need_new = worker.as_ref().is_none_or(|w| w.key != key);
        if need_new {
            // 先停旧 worker 再起新的，避免两个模型同时占显存
            *worker = None;
            let init = InitRequest {
                runtime_dll: ctx.runtime_dll.to_string_lossy().into_owned(),
                device_id: ctx.device_id,
                upscale: Some(UpscaleInit {
                    model_path: m.path.clone(),
                    scale: m.engine_scale as u32,
                    tile: m.tile,
                    tile_pad: m.tile_pad,
                }),
                interp: None,
            };
            let mut cfg = WorkerConfig::new(ctx.worker_exe.clone(), init);
            cfg.request_timeout = Duration::from_secs(120);
            cfg.max_restarts = 1;
            let mut client = WorkerClient::new(cfg);
            client
                .start()
                .map_err(|e| format!("这一帧高清化失败：{e}"))?;
            *worker = Some(PreviewWorker { key, client });
        }
        let wc = &mut worker.as_mut().expect("上面刚确保有 worker").client;
        let (up, uw, uh) = wc
            .upscale_ex(rgb, w, h)
            .map_err(|e| format!("这一帧高清化失败：{e}"))?;
        if up.len() != uw * uh * 3 {
            return Err("这一帧高清化失败：模型输出尺寸不对。".into());
        }
        let (tw, th) = (w * out_scale, h * out_scale);
        let final_rgb = if (uw, uh) == (tw, th) {
            up
        } else if uw > tw && uh > th {
            downscale_rgb_to(&up, uw, uh, tw, th)
        } else {
            return Err("这一帧高清化失败：模型输出尺寸不对。".into());
        };
        out_w = (w * out_scale) as u32;
        out_h = (h * out_scale) as u32;
        let after = dir.join(format!("frame_{cur}_after.png"));
        write_png_from_rgb(
            &ctx.ffmpeg,
            &final_rgb,
            out_w as usize,
            out_h as usize,
            &after,
        )?;
        after_path = Some(after.display().to_string());
        model_id = Some(m.id.clone());
        model_scale = m.scale as u32;
    }

    let before_str = before.display().to_string();
    allow_asset(app, &before_str);
    if let Some(p) = &after_path {
        allow_asset(app, p);
    }
    Ok(FrameView {
        before_path: before_str,
        after_path,
        in_width: media.width,
        in_height: media.height,
        out_width: out_w,
        out_height: out_h,
        frame_index,
        time: t,
        model: model_id,
        model_scale,
        out_scale: out_scale as u32,
        elapsed_ms: started.elapsed().as_millis() as u64,
        seq: cur,
    })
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
        let model_scale = spec.upscale_scale().map_err(|e| e.to_string())?;
        let downscale = match req.out_scale {
            Some(t) if t >= 1 && model_scale % t == 0 => model_scale / t,
            _ => 1,
        };
        let (path, variant_downscale) = ensure_upscale_variant(&ctx.models_dir, spec, downscale)
            .map_err(|e| {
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
            scale: model_scale,
            tile: spec.tile.unwrap_or(512),
            tile_pad: spec.tile_pad.unwrap_or(16),
            variant_downscale,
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
            target_fps: Some(req.target_fps.unwrap_or(60.0)),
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
    let output = resolve_output_path(&input, out_dir.as_deref(), card_suffix(card))
        .map_err(|e| e.to_string())?;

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
        trim_start: None,
        trim_duration: None,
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
    let mut task = dxvideo_core::Task::new(
        task_id.clone(),
        input.display().to_string(),
        output.display().to_string(),
        req.preset_id.clone().unwrap_or_else(|| "custom".into()),
    );
    task.status = TaskStatus::Running;
    {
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
        // 整段处理开始前释放单帧预览 worker，把显存让给正式任务
        let st0 = app_for_thread.state::<AppState>();
        if let Ok(mut pv) = st0.preview.lock() {
            pv.worker = None;
        }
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
                finish_task(&app_for_thread, &task_id_for_thread, TaskStatus::Done, None);
                let _ = app_for_thread.emit("run-done", done_view(&summary));
            }
            Err(EngineError::Cancelled) => {
                finish_task(
                    &app_for_thread,
                    &task_id_for_thread,
                    TaskStatus::Cancelled,
                    None,
                );
                let _ = app_for_thread.emit("run-cancelled", ());
            }
            Err(e) => {
                let msg = e.user_message_zh();
                finish_task(
                    &app_for_thread,
                    &task_id_for_thread,
                    TaskStatus::Failed,
                    Some(format!("{msg}（{e}）")),
                );
                let _ = app_for_thread.emit("run-error", RunErrorView { message: msg });
            }
        }
    });

    Ok(StartResponse {
        task_id,
        output_path: output.display().to_string(),
        output_name: file_name_of(&output.display().to_string()),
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

/// 清空“最近处理”记录（只清列表，不删除已生成的视频文件）。
#[tauri::command]
fn clear_recent(state: State<'_, AppState>) -> Result<(), String> {
    let mut tasks = state.tasks.lock().unwrap();
    tasks.clear_finished();
    tasks
        .save(&paths::tasks_path())
        .map_err(|e| format!("清空记录失败：{e}"))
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
    let mut ver_cmd = Command::new(&ctx.ffmpeg);
    ver_cmd.arg("-version");
    hide_console(&mut ver_cmd);
    let ffmpeg_ver = ver_cmd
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

fn main() {
    tauri::Builder::default()
        .setup(|app| {
            let state = AppState::load()?;
            app.manage(state);
            // 去掉 WebView2 自带的右键菜单（返回/刷新/另存为/打印…）：
            // 这是一个独立桌面应用，不需要浏览器的页面菜单。
            #[cfg(windows)]
            {
                use tauri::Manager;
                if let Some(win) = app.get_webview_window("main") {
                    let _ = win.with_webview(|webview| {
                        let controller = webview.controller();
                        unsafe {
                            if let Ok(core) = controller.CoreWebView2() {
                                if let Ok(settings) = core.Settings() {
                                    let _ = settings.SetAreDefaultContextMenusEnabled(false);
                                }
                            }
                        }
                    });
                }
            }
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            bootstrap,
            pick_video,
            pick_folder,
            probe_video,
            compare_images,
            preview_frame,
            enhance_frame,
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
            clear_recent
        ])
        .run(tauri::generate_context!())
        .expect("error while running DxVideo");
}
