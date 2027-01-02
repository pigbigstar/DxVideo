//! DxVideo 命令行：不做界面，先把核心能力完整跑通、可验证。
//!
//! 命令：probe / run / batch / presets list / models list|import|fetch / doctor

use std::collections::BTreeMap;
use std::fs;
use std::io::{IsTerminal, Write};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::OnceLock;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use dxvideo_core::{
    builtin_presets, paths, preset_for_card, recommend, smoothness_reason, suggest_upscale_model,
    AudioMode, Card, Catalog, ContentHint, MediaInfo, ModelKind, Preset, PresetStore,
    Recommendation, Settings,
};
use dxvideo_engine::{
    deterministic_output_path, encoder_display_zh, expected_audio_secs, probe_detail,
    resolve_output_path, resolve_video_encoder, run_pipeline, verify_output, Control, EngineError,
    InterpModelConfig, OutputSize, PipelineJob, Progress, RunPaths, RunSummary, Stage,
    UpscaleModelConfig, VerificationReport, VerifyExpect, VerifyMode, MAX_OUTPUT_EDGE,
};
use dxvideo_inference::{
    download_model, ensure_model, ensure_upscale_variant, import_model, model_status,
    ModelFileState,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};

static CTRL_CONTROL: OnceLock<Control> = OnceLock::new();
static CANCEL_SENT: AtomicBool = AtomicBool::new(false);
static JSON_MODE: AtomicBool = AtomicBool::new(false);

// ---------------------------------------------------------------------------
// 统一错误 / JSON 输出
// ---------------------------------------------------------------------------

#[derive(Debug)]
enum Fail {
    Usage(String),
    Msg(String),
    /// 输入视频不存在（结构化代码 input_not_found，不重试）。
    InputNotFound(String),
    Engine(EngineError),
}

impl From<EngineError> for Fail {
    fn from(e: EngineError) -> Self {
        Fail::Engine(e)
    }
}

fn error_obj(
    code: &str,
    message: impl Into<String>,
    detail: Option<String>,
    retryable: bool,
) -> Value {
    json!({
        "code": code,
        "message": message.into(),
        "detail": detail,
        "retryable": retryable,
    })
}

fn engine_error_value(e: &EngineError) -> Value {
    match e {
        EngineError::Cancelled => error_obj("cancelled", e.user_message_zh(), None, false),
        _ => error_obj(
            e.code(),
            e.user_message_zh(),
            Some(e.to_string()),
            e.retryable(),
        ),
    }
}

impl Fail {
    fn exit_code(&self) -> i32 {
        match self {
            Fail::Usage(_) => 2,
            Fail::Msg(_) | Fail::InputNotFound(_) => 1,
            Fail::Engine(EngineError::Cancelled) => 130,
            Fail::Engine(_) => 1,
        }
    }

    fn error_value(&self) -> Value {
        match self {
            Fail::Usage(m) => error_obj("usage", m.clone(), None, false),
            Fail::Msg(m) => error_obj("error", m.clone(), None, false),
            Fail::InputNotFound(path) => error_obj(
                "input_not_found",
                format!("找不到视频文件：{path}"),
                None,
                false,
            ),
            Fail::Engine(e) => engine_error_value(e),
        }
    }

    fn report(self) -> i32 {
        let code = self.exit_code();
        if json_mode() {
            // 统一结构：stdout 一行 JSON（非 ASCII 转义，PowerShell 5.1 也能直接 ConvertFrom-Json）
            let v = json!({
                "type": "error",
                "ok": false,
                "error": self.error_value(),
            });
            println!("{}", json_line(&v));
            return code;
        }
        match self {
            Fail::Usage(m) => eprintln!("用法错误：{m}"),
            Fail::Msg(m) => eprintln!("错误：{m}"),
            Fail::InputNotFound(path) => eprintln!("错误：找不到视频文件：{path}"),
            Fail::Engine(EngineError::Cancelled) => eprintln!("已取消，没有生成文件。"),
            Fail::Engine(e) => {
                eprintln!("错误：{}", e.user_message_zh());
                eprintln!("详情：{e}");
            }
        }
        code
    }
}

fn json_mode() -> bool {
    JSON_MODE.load(Ordering::Relaxed)
}

/// 把字符串里的非 ASCII 字符转成 `\uXXXX`（含代理对）。
/// serde_json 序列化结果里非 ASCII 只会出现在 JSON 字符串内部，所以逐字符转义后仍是合法 JSON，
/// 且整行是纯 ASCII/UTF-8 —— Windows PowerShell 5.1 不会因代码页不是 UTF-8 而中文乱码。
fn escape_non_ascii(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 16);
    for ch in s.chars() {
        if ch.is_ascii() {
            out.push(ch);
        } else {
            let mut buf = [0u16; 2];
            for u in ch.encode_utf16(&mut buf) {
                out.push_str(&format!("\\u{:04x}", u));
            }
        }
    }
    out
}

/// 单行 JSON（stdout / stderr 事件流用）。
fn json_line(v: &Value) -> String {
    escape_non_ascii(&serde_json::to_string(v).unwrap_or_else(|_| "{}".into()))
}

fn print_json_line(v: &Value) {
    println!("{}", json_line(v));
}

/// 把 JSON 报告写成 UTF-8 无 BOM 文本文件（保留原始中文，便于人工查看/程序读取）。
fn write_json_file(path: &Path, v: &Value) -> Result<(), Fail> {
    if let Some(p) = path.parent() {
        if !p.as_os_str().is_empty() {
            fs::create_dir_all(p)
                .map_err(|e| Fail::Msg(format!("无法创建目录 {}：{e}", p.display())))?;
        }
    }
    let text =
        serde_json::to_string_pretty(v).map_err(|e| Fail::Msg(format!("JSON 序列化失败：{e}")))?;
    fs::write(path, text.as_bytes())
        .map_err(|e| Fail::Msg(format!("写入 JSON 文件失败 {}：{e}", path.display())))
}

fn write_text_atomic(path: &Path, text: &str) -> std::io::Result<()> {
    if let Some(p) = path.parent() {
        if !p.as_os_str().is_empty() {
            fs::create_dir_all(p)?;
        }
    }
    let tmp = PathBuf::from(format!("{}.tmp", path.display()));
    fs::write(&tmp, text.as_bytes())?;
    if path.exists() {
        let _ = fs::remove_file(path);
    }
    fs::rename(&tmp, path)
}

fn now_unix() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

// ---------------------------------------------------------------------------
// 入口
// ---------------------------------------------------------------------------

fn main() {
    paths::migrate_legacy_data();
    install_signal_handler();
    let code = real_main();
    std::process::exit(code);
}

fn install_signal_handler() {
    let _ = ctrlc::set_handler(|| {
        if let Some(c) = CTRL_CONTROL.get() {
            if CANCEL_SENT.swap(true, Ordering::SeqCst) {
                std::process::exit(130);
            }
            eprintln!("\n正在取消…（再按一次 Ctrl+C 强制退出）");
            c.cancel();
        }
    });
}

fn real_main() -> i32 {
    let args: Vec<String> = std::env::args().skip(1).collect();
    // 供参数解析失败时也能输出结构化 JSON 错误
    JSON_MODE.store(args.iter().any(|a| a == "--json"), Ordering::Relaxed);
    if args.is_empty() || matches!(args[0].as_str(), "-h" | "--help" | "help") {
        print_help();
        return if args.is_empty() { 2 } else { 0 };
    }
    let (settings, setting_warn) = load_settings();
    if let Some(w) = setting_warn {
        if !json_mode() {
            eprintln!("提示：{w}");
        }
    }
    let cmd = args[0].as_str();
    let rest = &args[1..];
    let res: Result<i32, Fail> = match cmd {
        "probe" => cmd_probe(rest, &settings).map(|()| 0),
        "run" => cmd_run(rest, &settings).map(|()| 0),
        "batch" => cmd_batch(rest, &settings),
        "presets" => cmd_presets(rest).map(|()| 0),
        "models" => cmd_models(rest, &settings).map(|()| 0),
        "doctor" => cmd_doctor(rest, &settings).map(|()| 0),
        "-V" | "--version" | "version" => {
            if json_mode() {
                print_json_line(&json!({
                    "type": "version",
                    "ok": true,
                    "name": "dxvideo-cli",
                    "version": env!("CARGO_PKG_VERSION"),
                }));
            } else {
                println!("dxvideo-cli {}", env!("CARGO_PKG_VERSION"));
            }
            Ok(0)
        }
        other => Err(Fail::Usage(format!(
            "未知命令「{other}」，用 --help 查看用法"
        ))),
    };
    match res {
        Ok(code) => code,
        Err(e) => e.report(),
    }
}

fn print_help() {
    println!(
        "DxVideo — 本地高清放大 / 补帧（命令行版）

用法：dxvideo-cli <命令> [参数]

命令：
  probe <视频>                     读取视频信息
  run <视频> [选项]                处理单个视频（不指定步骤时自动推荐）
  batch <清单> [选项]              批量处理（清单支持 .txt 每行一个路径，或 .json）
  presets list                     列出内置与用户预设
  models list                      列出模型与安装状态（便携版优先读 exe 同目录 models/）
  models import <模型id> <文件>    导入本地 ONNX 权重（校验 sha256）
  models fetch <模型id>            按清单地址下载模型（当前未配置地址时提示手动导入）
  doctor                           检查 ffmpeg / 运行库 / worker / 模型

run / batch 通用选项：
  --card <clarity|smoothness|both>  直接指定「高清放大 / 补帧 / 一起做」
  --preset <id>                    使用指定预设（内置或用户预设）
  --upscale-model <id|none|auto>   明确指定超分模型（none = 不放大，auto = 自动挑）
  --interp-model <id|none|auto>    明确指定补帧模型（none = 不补帧，auto = 自动挑）
                                   只写 --upscale-model X 时表示“只放大”；两个都写才是“放大+补帧”
  --target-fps <1-240>             补到指定帧率（如 60）：24/25/30 帧源按时间轴真实补帧；
                                   源帧率已不低于目标时保持原样；不写时保留默认 2× 补帧
  --out-size <宽x高>               标准分辨率直出，如 1920x1080（任意比例超采样，一次编码完成）
  --out-height <高>                按源宽高比等比直出标准高度，如 1080（宽度自动取偶数）
  --out-scale <N>                  最终输出倍率（超采样）：如 4× 模型设 3 = 3840×2160（4K），
                                   设 2 = 2×；与 --out-size / --out-height 三选一
  --content <auto|anime|live>      画面内容提示（影响自动选模型）
  --out <文件>                     指定输出文件（单视频；已存在则拒绝覆盖）
  --out-dir <目录>                 指定输出目录（默认同输入目录或设置里的 output_dir）
  --audio <copy|aac|none>          覆盖音频处理方式
  --crf <0-51>                     覆盖编码质量（越小越清晰、文件越大）
  --encoder-preset <档位>          覆盖编码速度档（如 veryfast / medium）
  --encoder <auto|nvenc|qsv|amf|x264>
                                   视频编码器；默认 auto：优先显卡（NVENC/QSV/AMF），
                                   不可用时自动回退 CPU（x264）；导出始终为 MP4
  --tile <像素>                    覆盖超分分块大小（调试/显存不足时用）
  --verify <full|basic|off>        输出校验：full（默认）= 分辨率/帧率/时长/音频同步 +
                                   全量解码校验；basic = 只探测；off = 跳过（仅调试）
  --max-frames <N>                 只处理前 N 个输入帧（冒烟测试）
  --dry-run                        只打印方案，不处理（batch 时逐项列计划）
  --json                           stdout 输出 JSON（单视频一行；批量逐行事件），非 ASCII 用 \\uXXXX 转义，
                                   PowerShell 可直接解析；进度也自动改为 JSON 行写 stderr
  --json-progress                  单独开启：进度按 JSON 行输出到 stderr（每行带 type 字段）
  --json-out <文件>                把最终 JSON 报告另存为 UTF-8（无 BOM）文件

batch 专用选项：
  --retry <N>                      单个视频失败后重试次数（默认 1，仅对可重试错误重试）
  --state <文件>                   状态文件（默认与清单同目录 <清单名>.state.json）
  --force                          忽略已完成记录并覆盖已有输出（重新处理）
  清单 .txt：每行一个视频路径（# 开头为注释）；.json：路径数组或 [{{\"input\":\"a.mp4\",\"out\":\"...\"}}]
  再次运行同一清单：已完成（状态 done 且输出存在）的自动跳过；失败项自动重试；
  状态里没有记录但输出已存在的，会先校验，通过则视为已完成跳过，不通过则报错（加 --force 覆盖）。

通用选项（多数命令可用）：
  --ffmpeg <路径>  --ffprobe <路径>  --runtime <onnxruntime.dll 路径>
  --models-dir <目录>  --worker <dxvideo-worker 路径>  --device <GPU 序号>

路径自动识别：绿色版（便携版）会优先使用 exe 同目录的 models/、ffmpeg/、
onnxruntime.dll、dxvideo-worker.exe，找不到才回退设置文件（%LOCALAPPDATA%\\DxVideo\\settings.json）
与数据目录 %LOCALAPPDATA%\\DxVideo。
环境变量：DXVIDEO_FFMPEG / DXVIDEO_FFPROBE / DXVIDEO_ORT_DLL / DXVIDEO_MODELS_DIR / DXVIDEO_WORKER / DXVIDEO_DATA_DIR"
    );
}

fn load_settings() -> (Settings, Option<String>) {
    let path = paths::settings_path();
    match Settings::load(&path) {
        Ok(s) => (s, None),
        Err(e) => (
            Settings::default(),
            Some(format!(
                "设置文件 {} 读取失败（已用默认值）：{e}",
                path.display()
            )),
        ),
    }
}

// ---------------------------------------------------------------------------
// 参数与路径解析（便携版优先：exe 同目录 models / ffmpeg / worker / runtime）
// ---------------------------------------------------------------------------

#[derive(Default, Debug, Clone)]
struct SharedOpts {
    ffmpeg: Option<String>,
    ffprobe: Option<String>,
    runtime: Option<String>,
    models_dir: Option<String>,
    worker: Option<String>,
    device: Option<i32>,
}

fn take_shared(a: &str, args: &[String], i: &mut usize, o: &mut SharedOpts) -> Result<bool, Fail> {
    match a {
        "--ffmpeg" => o.ffmpeg = Some(val(args, i, a)?),
        "--ffprobe" => o.ffprobe = Some(val(args, i, a)?),
        "--runtime" => o.runtime = Some(val(args, i, a)?),
        "--models-dir" => o.models_dir = Some(val(args, i, a)?),
        "--worker" => o.worker = Some(val(args, i, a)?),
        "--device" => {
            o.device = Some(
                val(args, i, a)?
                    .parse()
                    .map_err(|_| Fail::Usage("--device 需要整数序号".into()))?,
            )
        }
        _ => return Ok(false),
    }
    Ok(true)
}

fn val(args: &[String], i: &mut usize, flag: &str) -> Result<String, Fail> {
    *i += 1;
    args.get(*i)
        .cloned()
        .ok_or_else(|| Fail::Usage(format!("{flag} 后面缺少参数")))
}

fn resolve_ffmpeg(o: &SharedOpts, s: &Settings) -> PathBuf {
    match &o.ffmpeg {
        Some(p) if !p.trim().is_empty() => PathBuf::from(p.trim()),
        _ => paths::locate_tool("ffmpeg", "DXVIDEO_FFMPEG", s.ffmpeg_path.as_deref()),
    }
}

fn resolve_ffprobe(o: &SharedOpts, s: &Settings) -> PathBuf {
    match &o.ffprobe {
        Some(p) if !p.trim().is_empty() => PathBuf::from(p.trim()),
        _ => paths::locate_tool("ffprobe", "DXVIDEO_FFPROBE", s.ffprobe_path.as_deref()),
    }
}

fn resolve_models_dir(o: &SharedOpts, s: &Settings) -> PathBuf {
    match &o.models_dir {
        Some(p) if !p.trim().is_empty() => PathBuf::from(p.trim()),
        _ => paths::resolve_models_dir(
            paths::env_path("DXVIDEO_MODELS_DIR"),
            s.models_dir.as_deref(),
        ),
    }
}

fn resolve_runtime(o: &SharedOpts, s: &Settings) -> PathBuf {
    match &o.runtime {
        Some(p) if !p.trim().is_empty() => PathBuf::from(p.trim()),
        _ => {
            paths::resolve_runtime_dll(paths::env_path("DXVIDEO_ORT_DLL"), s.runtime_dll.as_deref())
        }
    }
}

fn resolve_worker(o: &SharedOpts) -> PathBuf {
    match &o.worker {
        Some(p) if !p.trim().is_empty() => PathBuf::from(p.trim()),
        _ => paths::resolve_worker(paths::env_path("DXVIDEO_WORKER")),
    }
}

struct Ctx {
    ffmpeg: PathBuf,
    ffprobe: PathBuf,
    runtime: PathBuf,
    worker: PathBuf,
    models_dir: PathBuf,
    device_id: i32,
}

fn build_ctx(o: &SharedOpts, s: &Settings) -> Ctx {
    Ctx {
        ffmpeg: resolve_ffmpeg(o, s),
        ffprobe: resolve_ffprobe(o, s),
        runtime: resolve_runtime(o, s),
        worker: resolve_worker(o),
        models_dir: resolve_models_dir(o, s),
        device_id: o.device.unwrap_or(s.device_id),
    }
}

// ---------------------------------------------------------------------------
// probe
// ---------------------------------------------------------------------------

fn cmd_probe(args: &[String], settings: &Settings) -> Result<(), Fail> {
    let mut o = SharedOpts::default();
    let mut json_out = false;
    let mut json_file: Option<String> = None;
    let mut positional: Vec<String> = Vec::new();
    let mut i = 0;
    while i < args.len() {
        let a = args[i].as_str();
        if take_shared(a, args, &mut i, &mut o)? {
        } else if a == "--json" {
            json_out = true;
        } else if a == "--json-out" {
            json_file = Some(val(args, &mut i, a)?);
        } else if a.starts_with("--") {
            return Err(Fail::Usage(format!("probe 不认识选项 {a}")));
        } else {
            positional.push(args[i].clone());
        }
        i += 1;
    }
    if positional.len() != 1 {
        return Err(Fail::Usage("probe 需要且只接受一个视频文件".into()));
    }
    let ctx = build_ctx(&o, settings);
    let detail = probe_detail(&ctx.ffprobe, Path::new(&positional[0]))?;
    let report = json!({
        "type": "probe",
        "ok": true,
        "media": detail.media,
        "video_duration_secs": detail.video_duration_secs,
        "audio_duration_secs": detail.audio_duration_secs,
        "format_duration_secs": detail.format_duration_secs,
    });
    if let Some(p) = &json_file {
        write_json_file(Path::new(p), &report)?;
    }
    if json_out {
        print_json_line(&report);
    } else {
        print_media(&detail.media);
    }
    Ok(())
}

fn print_media(m: &MediaInfo) {
    println!("文件  {}", m.path);
    println!(
        "画面  {}×{} · {:.3} 帧/秒 · {:.2} 秒（{} 帧）",
        m.width,
        m.height,
        m.fps,
        m.duration_secs,
        m.expected_input_frames()
    );
    let br = m
        .video_bitrate_bps
        .map(|b| format!("{:.2} Mbps", b as f64 / 1_000_000.0))
        .unwrap_or_else(|| "未知".into());
    println!(
        "编码  {} / {} · 视频码率 {}",
        m.video_codec,
        m.pix_fmt.as_deref().unwrap_or("未知像素格式"),
        br
    );
    println!(
        "声音  {}",
        match (&m.has_audio, &m.audio_codec) {
            (true, Some(c)) => c.as_str(),
            (true, None) => "有（未知编码）",
            (false, _) => "无",
        }
    );
    if let Some(s) = m.size_bytes {
        println!("大小  {}", fmt_bytes(s));
    }
    println!("摘要  {}", m.summary_zh());
}

// ---------------------------------------------------------------------------
// run 选项
// ---------------------------------------------------------------------------

#[derive(Default, Clone)]
struct RunOpts {
    shared: SharedOpts,
    positionals: Vec<String>,
    card: Option<String>,
    preset: Option<String>,
    content: Option<String>,
    out: Option<String>,
    out_dir: Option<String>,
    audio: Option<String>,
    crf: Option<u8>,
    enc_preset: Option<String>,
    encoder: Option<String>,
    tile: Option<u32>,
    max_frames: Option<u64>,
    out_scale: Option<u32>,
    out_size: Option<OutputSize>,
    out_height: Option<u32>,
    target_fps: Option<f64>,
    upscale_model: Option<String>,
    interp_model: Option<String>,
    verify: Option<VerifyMode>,
    timeout: Option<u64>,
    max_restarts: Option<u32>,
    dry_run: bool,
    json: bool,
    json_progress: bool,
    json_out: Option<String>,
    // batch 专用
    retry: Option<u32>,
    state: Option<String>,
    force: bool,
    /// 内部使用：批量模式（输出路径固定、已有输出不视为错误）
    batch_mode: bool,
    // 以下三个仅用于自动化验收取消/暂停（不写进 --help）
    qa_cancel_after_ms: Option<u64>,
    qa_pause_after_ms: Option<u64>,
    qa_resume_after_ms: Option<u64>,
}

fn parse_verify(s: &str) -> Result<VerifyMode, Fail> {
    match s.to_ascii_lowercase().as_str() {
        "full" | "all" => Ok(VerifyMode::Full),
        "basic" | "probe" => Ok(VerifyMode::Basic),
        "off" | "none" | "skip" => Ok(VerifyMode::Off),
        other => Err(Fail::Usage(format!(
            "未知校验级别「{other}」，可选 full / basic / off"
        ))),
    }
}

fn validate_out_size(s: OutputSize) -> Result<OutputSize, String> {
    if s.width == 0 || s.height == 0 {
        return Err("输出尺寸必须大于 0".into());
    }
    if s.width % 2 != 0 || s.height % 2 != 0 {
        return Err(format!(
            "输出尺寸需为偶数（yuv420p 编码要求），收到 {}×{}",
            s.width, s.height
        ));
    }
    if s.width as usize > MAX_OUTPUT_EDGE || s.height as usize > MAX_OUTPUT_EDGE {
        return Err(format!(
            "输出尺寸 {}×{} 超过硬件编码上限（最长边 {MAX_OUTPUT_EDGE} 像素）",
            s.width, s.height
        ));
    }
    Ok(s)
}

fn parse_out_size(s: &str) -> Result<OutputSize, Fail> {
    let norm = s.trim().replace(['×', '*'], "x").to_ascii_lowercase();
    let (a, b) = norm
        .split_once('x')
        .ok_or_else(|| Fail::Usage("--out-size 格式应为 宽x高，例如 1920x1080".into()))?;
    let width: u32 = a
        .trim()
        .parse()
        .map_err(|_| Fail::Usage("--out-size 的宽度必须是正整数，例如 1920x1080".into()))?;
    let height: u32 = b
        .trim()
        .parse()
        .map_err(|_| Fail::Usage("--out-size 的高度必须是正整数，例如 1920x1080".into()))?;
    validate_out_size(OutputSize::new(width, height)).map_err(Fail::Usage)
}

fn parse_out_height(s: &str) -> Result<u32, Fail> {
    let h: u32 = s
        .trim()
        .parse()
        .map_err(|_| Fail::Usage("--out-height 需要正整数，例如 1080".into()))?;
    validate_out_size(OutputSize::new(1920, h))
        .map(|_| h)
        .map_err(|e| Fail::Usage(format!("--out-height 不合法：{e}")))
}

fn parse_run_opts(args: &[String]) -> Result<RunOpts, Fail> {
    let mut o = RunOpts::default();
    let mut i = 0;
    while i < args.len() {
        let a = args[i].as_str();
        if take_shared(a, args, &mut i, &mut o.shared)? {
        } else {
            match a {
                "--card" => o.card = Some(val(args, &mut i, a)?),
                "--preset" => o.preset = Some(val(args, &mut i, a)?),
                "--content" => o.content = Some(val(args, &mut i, a)?),
                "--upscale-model" => o.upscale_model = Some(val(args, &mut i, a)?),
                "--interp-model" => o.interp_model = Some(val(args, &mut i, a)?),
                "--out" => o.out = Some(val(args, &mut i, a)?),
                "--out-dir" => o.out_dir = Some(val(args, &mut i, a)?),
                "--audio" => o.audio = Some(val(args, &mut i, a)?),
                "--crf" => {
                    o.crf = Some(
                        val(args, &mut i, a)?
                            .parse()
                            .map_err(|_| Fail::Usage("--crf 需要 0..=51 的整数".into()))?,
                    )
                }
                "--encoder-preset" => o.enc_preset = Some(val(args, &mut i, a)?),
                "--encoder" => o.encoder = Some(val(args, &mut i, a)?),
                "--tile" => {
                    o.tile = Some(
                        val(args, &mut i, a)?
                            .parse()
                            .map_err(|_| Fail::Usage("--tile 需要整数像素".into()))?,
                    )
                }
                "--max-frames" => {
                    o.max_frames = Some(
                        val(args, &mut i, a)?
                            .parse()
                            .map_err(|_| Fail::Usage("--max-frames 需要正整数".into()))?,
                    )
                }
                "--out-scale" => {
                    let n: u32 = val(args, &mut i, a)?
                        .parse()
                        .map_err(|_| Fail::Usage("--out-scale 需要正整数".into()))?;
                    if n == 0 {
                        return Err(Fail::Usage("--out-scale 需要正整数".into()));
                    }
                    o.out_scale = Some(n);
                }
                "--out-size" => {
                    let v = val(args, &mut i, a)?;
                    o.out_size = Some(parse_out_size(&v)?);
                }
                "--out-height" => {
                    let v = val(args, &mut i, a)?;
                    o.out_height = Some(parse_out_height(&v)?);
                }
                "--target-fps" => {
                    let fps: f64 = val(args, &mut i, a)?
                        .parse()
                        .map_err(|_| Fail::Usage("--target-fps 需要 1 到 240 之间的数字".into()))?;
                    if !fps.is_finite() || !(1.0..=240.0).contains(&fps) {
                        return Err(Fail::Usage("--target-fps 需要 1 到 240 之间的数字".into()));
                    }
                    o.target_fps = Some(fps);
                }
                "--verify" => {
                    let v = val(args, &mut i, a)?;
                    o.verify = Some(parse_verify(&v)?);
                }
                "--timeout" => {
                    o.timeout = Some(
                        val(args, &mut i, a)?
                            .parse()
                            .map_err(|_| Fail::Usage("--timeout 需要秒数".into()))?,
                    )
                }
                "--max-restarts" => {
                    o.max_restarts = Some(
                        val(args, &mut i, a)?
                            .parse()
                            .map_err(|_| Fail::Usage("--max-restarts 需要整数".into()))?,
                    )
                }
                "--retry" => {
                    o.retry = Some(
                        val(args, &mut i, a)?
                            .parse()
                            .map_err(|_| Fail::Usage("--retry 需要非负整数".into()))?,
                    )
                }
                "--state" => o.state = Some(val(args, &mut i, a)?),
                "--force" => o.force = true,
                "--dry-run" => o.dry_run = true,
                "--json" => o.json = true,
                "--json-progress" => o.json_progress = true,
                "--json-out" => o.json_out = Some(val(args, &mut i, a)?),
                "--qa-cancel-after-ms" => {
                    o.qa_cancel_after_ms = Some(
                        val(args, &mut i, a)?
                            .parse()
                            .map_err(|_| Fail::Usage("--qa-cancel-after-ms 需要毫秒数".into()))?,
                    )
                }
                "--qa-pause-after-ms" => {
                    o.qa_pause_after_ms = Some(
                        val(args, &mut i, a)?
                            .parse()
                            .map_err(|_| Fail::Usage("--qa-pause-after-ms 需要毫秒数".into()))?,
                    )
                }
                "--qa-resume-after-ms" => {
                    o.qa_resume_after_ms = Some(
                        val(args, &mut i, a)?
                            .parse()
                            .map_err(|_| Fail::Usage("--qa-resume-after-ms 需要毫秒数".into()))?,
                    )
                }
                _ if a.starts_with("--") => return Err(Fail::Usage(format!("不认识选项 {a}"))),
                _ => o.positionals.push(args[i].clone()),
            }
        }
        i += 1;
    }
    if o.json {
        // --json 时进度 / 批量事件也统一按 JSON 行写到 stderr，避免混合中文文本
        o.json_progress = true;
    }
    Ok(o)
}

fn parse_card(s: &str) -> Result<Card, Fail> {
    match s.to_ascii_lowercase().as_str() {
        "clarity" | "clear" | "更清楚" | "高清放大" => Ok(Card::Clarity),
        "smoothness" | "smooth" | "更流畅" | "补帧" => Ok(Card::Smoothness),
        "both" | "两个都要" | "一起做" => Ok(Card::Both),
        _ => Err(Fail::Usage(format!(
            "未知卡片「{s}」，可选 clarity / smoothness / both"
        ))),
    }
}

fn parse_content(s: Option<&str>) -> Result<ContentHint, Fail> {
    match s.unwrap_or("auto").to_ascii_lowercase().as_str() {
        "auto" | "自动" => Ok(ContentHint::Auto),
        "anime" | "animation" | "动画" | "动漫" => Ok(ContentHint::Anime),
        "live" | "live_action" | "实拍" | "真人" => Ok(ContentHint::LiveAction),
        other => Err(Fail::Usage(format!(
            "未知内容提示「{other}」，可选 auto / anime / live"
        ))),
    }
}

fn parse_audio(s: &str) -> Result<AudioMode, Fail> {
    match s.to_ascii_lowercase().as_str() {
        "copy" | "keep" | "原样" => Ok(AudioMode::Copy),
        "aac" => Ok(AudioMode::Aac),
        "none" | "off" | "不要" => Ok(AudioMode::None),
        other => Err(Fail::Usage(format!(
            "未知音频模式「{other}」，可选 copy / aac / none"
        ))),
    }
}

fn is_none_token(s: &str) -> bool {
    matches!(
        s.trim().to_ascii_lowercase().as_str(),
        "none" | "off" | "no" | "不" | "无"
    )
}

fn is_auto_token(s: &str) -> bool {
    matches!(s.trim().to_ascii_lowercase().as_str(), "auto" | "自动")
}

fn same_path(a: &Path, b: &Path) -> bool {
    match (fs::canonicalize(a), fs::canonicalize(b)) {
        (Ok(x), Ok(y)) => x == y,
        _ => a == b,
    }
}

// ---------------------------------------------------------------------------
// 方案（计划）
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize)]
struct RunPlan {
    media: MediaInfo,
    /// 实际采用的卡片（由最终步骤决定）。
    card: Card,
    recommendation: Recommendation,
    preset: Preset,
    /// builtin / user / manual
    preset_source: String,
    preset_builtin: bool,
    output: PathBuf,
    output_width: usize,
    output_height: usize,
    output_fps: f64,
    fps_ratio: f64,
    /// none / multiply / target / passthrough
    fps_mode: String,
    input_frames_planned: u64,
    output_frames_est: u64,
    job: PipelineJob,
}

fn build_plan(
    o: &RunOpts,
    input: &Path,
    ctx: &Ctx,
    catalog: &Catalog,
    store: &PresetStore,
    settings: &Settings,
) -> Result<RunPlan, Fail> {
    if !input.is_file() {
        return Err(Fail::InputNotFound(input.display().to_string()));
    }
    if o.card.is_some() && o.preset.is_some() {
        return Err(Fail::Usage("--card 与 --preset 只能二选一".into()));
    }
    if o.out_size.is_some() && o.out_height.is_some() {
        return Err(Fail::Usage("--out-size 与 --out-height 只能二选一".into()));
    }
    if (o.out_size.is_some() || o.out_height.is_some()) && o.out_scale.is_some() {
        return Err(Fail::Usage(
            "--out-size / --out-height 与 --out-scale 只能三选一".into(),
        ));
    }
    let detail = probe_detail(&ctx.ffprobe, input)?;
    let media = detail.media.clone();
    let hint = parse_content(o.content.as_deref())?;
    let mut recommendation = recommend(&media, hint, catalog);

    // —— 1. 选基础预设 / 模型 ——
    let explicit_up = o.upscale_model.as_deref();
    let explicit_ip = o.interp_model.as_deref();
    let explicit_models = explicit_up.is_some() || explicit_ip.is_some();

    let (mut preset, source): (Preset, &'static str) = if let Some(id) = &o.preset {
        let (p, builtin) = store
            .find(id)
            .ok_or_else(|| Fail::Usage(format!("找不到预设「{id}」，用 presets list 查看")))?;
        (p, if builtin { "builtin" } else { "user" })
    } else if let Some(c) = &o.card {
        (preset_for_card(parse_card(c)?), "builtin")
    } else if explicit_models {
        // 显式模型模式：只做明确指定的步骤；未写的步骤不做
        let want_up = explicit_up.map(|v| !is_none_token(v)).unwrap_or(false);
        let want_ip = explicit_ip.map(|v| !is_none_token(v)).unwrap_or(false);
        if !want_up && !want_ip {
            return Err(Fail::Usage(
                "至少保留一个处理步骤：--upscale-model / --interp-model 不能都是 none".into(),
            ));
        }
        let card = match (want_up, want_ip) {
            (true, true) => Card::Both,
            (true, false) => Card::Clarity,
            _ => Card::Smoothness,
        };
        let mut p = preset_for_card(card);
        p.id = "manual".into();
        p.name = "手动指定".into();
        p.description = "命令行明确指定放大 / 补帧模型".into();
        (p, "manual")
    } else if o.target_fps.is_some() {
        let card = if recommendation.needs_clarity {
            Card::Both
        } else {
            Card::Smoothness
        };
        (preset_for_card(card), "builtin")
    } else {
        (preset_for_card(recommendation.card), "builtin")
    };

    // 内置预设按内容提示选超分模型（用户预设不改；显式 --upscale-model 会覆盖）
    if source == "builtin" && preset.uses_upscale() && explicit_up.is_none() {
        if let Some(id) = suggest_upscale_model(catalog, hint) {
            preset.upscale_model = Some(id);
        }
    }
    // 显式模型覆盖（none / auto / 具体 id）
    if let Some(v) = explicit_up {
        if is_none_token(v) {
            preset.upscale_model = None;
        } else if is_auto_token(v) {
            preset.upscale_model = suggest_upscale_model(catalog, hint);
        } else {
            preset.upscale_model = Some(v.trim().to_string());
        }
    }
    if let Some(v) = explicit_ip {
        if is_none_token(v) {
            preset.interp_model = None;
        } else if is_auto_token(v) {
            preset.interp_model = catalog
                .verified(ModelKind::Interp)
                .first()
                .map(|m| m.id.clone());
        } else {
            preset.interp_model = Some(v.trim().to_string());
        }
    }
    if preset.upscale_model.is_none() && preset.interp_model.is_none() {
        return Err(Fail::Usage(
            "至少保留一个处理步骤（高清放大或补帧）；当前方案没有可用步骤".into(),
        ));
    }
    if o.target_fps.is_some() && preset.interp_model.is_none() {
        return Err(Fail::Usage(
            "--target-fps 需要启用补帧步骤（--card smoothness/both、--preset，或 --interp-model <模型>）"
                .into(),
        ));
    }
    if (o.out_size.is_some() || o.out_height.is_some()) && preset.upscale_model.is_none() {
        return Err(Fail::Usage(
            "--out-size / --out-height 需要超分模型（--upscale-model <模型> 或 --card clarity/both）"
                .into(),
        ));
    }
    if o.out_scale.is_some() && preset.upscale_model.is_none() {
        return Err(Fail::Usage("--out-scale 需要超分模型".into()));
    }

    if let Some(crf) = o.crf {
        preset.crf = crf;
    }
    if let Some(p) = &o.enc_preset {
        preset.encoder_preset = p.clone();
    }
    if let Some(a) = &o.audio {
        preset.audio_mode = parse_audio(a)?;
    }
    if let Some(t) = o.tile {
        if !preset.uses_upscale() {
            return Err(Fail::Usage(
                "当前方案不含「高清放大」步骤，--tile 无效".into(),
            ));
        }
        preset.tile_override = Some(t);
    }
    let card_now = match (
        preset.upscale_model.is_some(),
        preset.interp_model.is_some(),
    ) {
        (true, true) => Card::Both,
        (true, false) => Card::Clarity,
        (false, true) => Card::Smoothness,
        (false, false) => return Err(Fail::Usage("至少保留一个处理步骤".into())),
    };
    preset.card = Some(card_now);
    preset
        .check(catalog)
        .map_err(|e| Fail::Msg(format!("方案参数不合法：{e}")))?;

    // —— 2. 目标输出尺寸（标准分辨率直出 / 整数倍 / 默认模型直出） ——
    let target_explicit: Option<OutputSize> = if let Some(s) = o.out_size {
        Some(s)
    } else if let Some(hh) = o.out_height {
        let ratio = hh as f64 / media.height as f64;
        let w_calc = (media.width as f64 * ratio).round();
        let w_even = (((w_calc / 2.0).round() as u32).max(1)) * 2;
        Some(OutputSize::new(w_even, hh))
    } else {
        None
    };

    let upscale = match &preset.upscale_model {
        Some(id) => {
            let spec = catalog.get(id).map_err(|e| Fail::Msg(e.to_string()))?;
            let scale = spec.upscale_scale().map_err(|e| Fail::Msg(e.to_string()))?;
            let (variant_req, mut target_variant) = if let Some(target) = target_explicit {
                // 选能满足目标尺寸的最小模型内部输出倍率（优先用内置变体，省算力）
                let mut best: Option<(u32, u32)> = None; // (engine_scale, variant_downscale)
                for d in 1..=scale {
                    if scale % d != 0 {
                        continue;
                    }
                    if d > 1 && !spec.variants.contains_key(&d.to_string()) {
                        continue;
                    }
                    let es = scale / d;
                    let out_w = media.width as usize * es as usize;
                    let out_h = media.height as usize * es as usize;
                    if out_w >= target.width as usize
                        && out_h >= target.height as usize
                        && best.is_none_or(|(b, _)| es < b)
                    {
                        best = Some((es, d));
                    }
                }
                let Some((_, d)) = best else {
                    let max_w = media.width as usize * scale as usize;
                    let max_h = media.height as usize * scale as usize;
                    return Err(Fail::Msg(format!(
                        "输出尺寸 {}×{} 超过模型「{}」的最大输出 {max_w}×{max_h}（源 {}×{} ×{scale}）；请改用更大倍率的模型，或降低 --out-size / --out-height",
                        target.width, target.height, spec.name, media.width, media.height
                    )));
                };
                (d, Some(target))
            } else {
                let d = match o.out_scale {
                    Some(t) if scale % t == 0 => scale / t,
                    _ => 1,
                };
                (d, None)
            };
            if let Some(target) = target_explicit {
                if target.width as usize > MAX_OUTPUT_EDGE
                    || target.height as usize > MAX_OUTPUT_EDGE
                {
                    return Err(Fail::Msg(format!(
                        "输出尺寸 {}×{} 超过硬件编码上限（最长边 {MAX_OUTPUT_EDGE} 像素）；请降低 --out-size / --out-height",
                        target.width, target.height
                    )));
                }
                target_variant = Some(target);
            }
            let (path, variant_downscale) =
                ensure_upscale_variant(&ctx.models_dir, spec, variant_req).map_err(|e| {
                    Fail::Msg(format!(
                        "模型「{}」不可用：{e}。\n提示：把权重放到 {}，或用 models import 导入",
                        spec.name,
                        ctx.models_dir.display()
                    ))
                })?;
            let engine_scale = (scale / variant_downscale.max(1)).max(1);
            if let Some(target) = target_variant {
                let max_w = media.width as usize * engine_scale as usize;
                let max_h = media.height as usize * engine_scale as usize;
                if target.width as usize > max_w || target.height as usize > max_h {
                    return Err(Fail::Msg(format!(
                        "输出尺寸 {}×{} 超过模型当前可用倍率的输出上限 {max_w}×{max_h}",
                        target.width, target.height
                    )));
                }
            }
            Some(UpscaleModelConfig {
                id: spec.id.clone(),
                path,
                scale,
                tile: preset.tile_override.or(spec.tile).unwrap_or(512),
                tile_pad: spec.tile_pad.unwrap_or(16),
                variant_downscale,
            })
        }
        None => None,
    };

    let interp = match &preset.interp_model {
        Some(id) => {
            let spec = catalog.get(id).map_err(|e| Fail::Msg(e.to_string()))?;
            let path = ensure_model(&ctx.models_dir, spec).map_err(|e| {
                Fail::Msg(format!(
                    "模型「{}」不可用：{e}。\n提示：把权重放到 {}，或用 models import 导入",
                    spec.name,
                    ctx.models_dir.display()
                ))
            })?;
            Some(InterpModelConfig {
                id: spec.id.clone(),
                path,
                pad_multiple: spec.pad_multiple.unwrap_or(64),
                fps_multiplier: preset.fps_multiplier,
                target_fps: o.target_fps,
            })
        }
        None => None,
    };

    // —— 3. 输出路径 ——
    let out_dir = o
        .out_dir
        .as_ref()
        .filter(|s| !s.trim().is_empty())
        .map(PathBuf::from)
        .or_else(|| {
            settings
                .output_dir
                .as_ref()
                .filter(|s| !s.trim().is_empty())
                .map(PathBuf::from)
        });
    let output = match &o.out {
        Some(p) => {
            let p = PathBuf::from(p);
            if !o.batch_mode && p.exists() {
                return Err(Fail::Msg(format!(
                    "输出文件已存在，不会覆盖：{}",
                    p.display()
                )));
            }
            p
        }
        None => {
            if o.batch_mode {
                deterministic_output_path(input, out_dir.as_deref(), &preset.output_suffix)?
            } else {
                resolve_output_path(input, out_dir.as_deref(), &preset.output_suffix)?
            }
        }
    };
    if same_path(input, &output) {
        return Err(Fail::Msg(format!(
            "输出路径不能和原视频相同：{}",
            input.display()
        )));
    }

    let job = PipelineJob {
        input: input.to_path_buf(),
        output: output.clone(),
        upscale,
        interp,
        crf: preset.crf,
        encoder_preset: preset.encoder_preset.clone(),
        video_encoder: o
            .encoder
            .clone()
            .unwrap_or_else(|| preset.video_encoder.clone()),
        audio_mode: preset.audio_mode,
        scene_cut_threshold: preset.scene_cut_threshold,
        max_frames: o.max_frames,
        trim_start: None,
        trim_duration: None,
        out_scale: if target_explicit.is_some() {
            None
        } else {
            o.out_scale
        },
        out_size: target_explicit,
        verify: o.verify.unwrap_or(VerifyMode::Full),
    };
    job.validate().map_err(Fail::Usage)?;

    // —— 4. 输出尺寸 / 帧率 / 帧数（dry-run、进度、结果、校验统一用同一套计算） ——
    let model_scale = job.upscale.as_ref().map(|u| u.scale as usize).unwrap_or(1);
    let raw_w = match job.out_size {
        Some(s) => s.width as usize,
        None => media.width as usize * job.out_scale.map(|s| s as usize).unwrap_or(model_scale),
    };
    let raw_h = match job.out_size {
        Some(s) => s.height as usize,
        None => media.height as usize * job.out_scale.map(|s| s as usize).unwrap_or(model_scale),
    };
    let output_width = raw_w + raw_w % 2;
    let output_height = raw_h + raw_h % 2;
    if output_width > MAX_OUTPUT_EDGE || output_height > MAX_OUTPUT_EDGE {
        return Err(Fail::Msg(format!(
            "输出尺寸 {output_width}×{output_height} 超过硬件编码上限（最长边 {MAX_OUTPUT_EDGE} 像素）；可改用 --out-size 1920x1080 或 --out-height 1080 等标准分辨率直出，或降低 --out-scale"
        )));
    }

    let src_fps = if media.fps > 0.0 { media.fps } else { 30.0 };
    let mut out_fps = src_fps;
    let mut fps_mode = "none";
    if let Some(i) = &job.interp {
        match i.target_fps {
            Some(t) => {
                if t > src_fps * 1.001 {
                    out_fps = t;
                    fps_mode = "target";
                } else {
                    out_fps = src_fps;
                    fps_mode = "passthrough";
                }
            }
            None => {
                out_fps = src_fps * i.fps_multiplier as f64;
                fps_mode = "multiply";
            }
        }
    }
    let fps_ratio = (out_fps / src_fps).max(1.0);
    // 推荐理由与实际方案 / 输出帧率保持一致：
    // - 不放大时去掉清晰度细节理由；不补帧（或源已够流畅原样直通）时去掉补帧理由；
    // - 补帧时写实际补到的帧率（默认 2× 或 --target-fps 指定的值）。
    const GENERIC_REASONS: [&str; 3] = [
        "这个视频已经又清晰又流畅；想再提升也可以手动选择",
        "清晰度已经不错，主要提升流畅度",
        "帧率已经足够流畅，主要提升清晰度",
    ];
    let clarity_details: Vec<String> = recommendation
        .reasons
        .iter()
        .filter(|r| !r.contains("补到每秒") && !GENERIC_REASONS.contains(&r.as_str()))
        .cloned()
        .collect();
    let mut reasons: Vec<String> = Vec::new();
    if job.upscale.is_some() {
        reasons.extend(clarity_details);
    }
    if job.interp.is_some() {
        if fps_mode == "passthrough" {
            recommendation.target_fps = None;
            reasons.push(format!(
                "源视频已是每秒 {:.0} 帧，保持原帧率不补帧",
                src_fps
            ));
        } else {
            recommendation.target_fps = Some(out_fps);
            reasons.push(smoothness_reason(src_fps, out_fps));
        }
    } else {
        recommendation.target_fps = None;
    }
    if reasons.is_empty() {
        reasons.push(GENERIC_REASONS[0].to_string());
    }
    recommendation.reasons = reasons;
    let planned_in = match o.max_frames {
        Some(n) => n,
        None => media.expected_input_frames().max(1),
    };
    Ok(RunPlan {
        media,
        card: card_now,
        recommendation,
        preset,
        preset_source: source.to_string(),
        preset_builtin: source == "builtin",
        output,
        output_width,
        output_height,
        output_fps: out_fps,
        fps_ratio,
        fps_mode: fps_mode.to_string(),
        input_frames_planned: planned_in,
        output_frames_est: ((planned_in as f64) * fps_ratio).round().max(1.0) as u64,
        job,
    })
}

fn audio_text(a: AudioMode) -> &'static str {
    match a {
        AudioMode::Copy => "保持原样（直接复制；不兼容时自动转 AAC）",
        AudioMode::Aac => "转为 AAC",
        AudioMode::None => "不要声音",
    }
}

fn print_plan(p: &RunPlan, catalog: &Catalog) {
    let m = &p.media;
    println!("视频  {}", m.path);
    println!(
        "      {} · {:.0} 帧/秒 · {}",
        m.summary_zh(),
        m.fps,
        if m.has_audio {
            "有声音"
        } else {
            "无声音"
        }
    );
    let source_note = match p.preset_source.as_str() {
        "user" => "；使用自定义预设",
        "manual" => "；命令行手动指定",
        _ => "",
    };
    println!(
        "推荐  {}（置信度 {:.0}%）{}",
        p.recommendation.card.title_zh(),
        p.recommendation.confidence * 100.0,
        source_note
    );
    for r in &p.recommendation.reasons {
        println!("      · {r}");
    }
    println!(
        "方案  {}（{}）｜ {}",
        p.preset.name,
        p.preset.id,
        p.card.title_zh()
    );
    if let Some(u) = &p.job.upscale {
        let name = catalog.get(&u.id).map(|s| s.name.as_str()).unwrap_or(&u.id);
        let actual = (u.scale / u.variant_downscale.max(1)).max(1);
        if actual != u.scale {
            println!(
                "      高清放大｜{name} ×{}（内置变体 {actual}× 输出）· 分块 {}",
                u.scale, u.tile
            );
        } else {
            println!("      高清放大｜{name} ×{} · 分块 {}", u.scale, u.tile);
        }
    }
    if let Some(i) = &p.job.interp {
        let name = catalog.get(&i.id).map(|s| s.name.as_str()).unwrap_or(&i.id);
        match p.fps_mode.as_str() {
            "target" => println!(
                "      补帧｜{name} · 补到 {:.2} 帧/秒（源 {:.2} 帧/秒，×{:.2}）",
                p.output_fps, p.media.fps, p.fps_ratio
            ),
            "passthrough" => println!(
                "      补帧｜{name} · 源 {:.2} 帧/秒已不低于目标，保持原帧率逐帧直通",
                p.output_fps
            ),
            _ => println!(
                "      补帧｜{name} · 帧率 ×{} → {:.2} 帧/秒（源 {:.2} 帧/秒）",
                i.fps_multiplier, p.output_fps, p.media.fps
            ),
        }
    }
    let scale_note = match p.job.out_size {
        Some(s) => {
            let model_out_w = p.media.width as usize
                * p.job
                    .upscale
                    .as_ref()
                    .map(|u| (u.scale / u.variant_downscale.max(1)).max(1) as usize)
                    .unwrap_or(1);
            let model_out_h = p.media.height as usize
                * p.job
                    .upscale
                    .as_ref()
                    .map(|u| (u.scale / u.variant_downscale.max(1)).max(1) as usize)
                    .unwrap_or(1);
            if model_out_w == s.width as usize && model_out_h == s.height as usize {
                "标准分辨率直出".to_string()
            } else {
                format!(
                    "超采样到标准分辨率（先 {}×{} 再缩放）",
                    model_out_w, model_out_h
                )
            }
        }
        None => {
            let model_scale = p
                .job
                .upscale
                .as_ref()
                .map(|u| u.scale as usize)
                .unwrap_or(1);
            let out_scale = p.job.out_scale.map(|s| s as usize).unwrap_or(model_scale);
            if out_scale < model_scale {
                format!("{model_scale}× 超采样到 {out_scale}×")
            } else {
                String::new()
            }
        }
    };
    println!("输出  {}", p.output.display());
    if scale_note.is_empty() {
        println!(
            "      尺寸 {}×{} · 预计 {} 帧 · 质量 crf {} · 编码 {}（{}） · 格式 MP4 · 音频 {}",
            p.output_width,
            p.output_height,
            p.output_frames_est,
            p.preset.crf,
            p.preset.video_encoder,
            p.preset.encoder_preset,
            audio_text(p.preset.audio_mode)
        );
    } else {
        println!(
            "      尺寸 {}×{}（{}）· 预计 {} 帧 · 质量 crf {} · 编码 {}（{}） · 格式 MP4 · 音频 {}",
            p.output_width,
            p.output_height,
            scale_note,
            p.output_frames_est,
            p.preset.crf,
            p.preset.video_encoder,
            p.preset.encoder_preset,
            audio_text(p.preset.audio_mode)
        );
    }
    println!(
        "      校验 {}",
        match p.job.verify {
            VerifyMode::Full =>
                "输出后自动校验：分辨率 / 帧率 / 时长 / 音频同步 / 全量解码（full）",
            VerifyMode::Basic => "输出后自动校验：分辨率 / 帧率 / 时长 / 音频同步（basic）",
            VerifyMode::Off => "不校验（off）",
        }
    );
}

// ---------------------------------------------------------------------------
// 进度输出
// ---------------------------------------------------------------------------

struct ProgressPrinter {
    json: bool,
    tty: bool,
    last_pct: i32,
    last_stage: Option<Stage>,
    line_open: bool,
    /// 批量模式：进度事件带上当前视频序号 / id
    item: Option<(usize, String)>,
}

impl ProgressPrinter {
    fn new(json: bool) -> Self {
        Self {
            json,
            tty: std::io::stderr().is_terminal(),
            last_pct: -1,
            last_stage: None,
            line_open: false,
            item: None,
        }
    }

    fn with_item(json: bool, index: usize, id: &str) -> Self {
        let mut p = Self::new(json);
        p.item = Some((index, id.to_string()));
        p
    }

    fn on_progress(&mut self, p: &Progress) {
        if self.json {
            let pv = serde_json::to_value(p).unwrap_or_else(|_| json!({}));
            let event = match &self.item {
                Some((index, id)) => {
                    json!({"type": "item_progress", "index": index, "id": id, "progress": pv})
                }
                None => {
                    let mut obj = match pv {
                        Value::Object(m) => m,
                        _ => Map::new(),
                    };
                    obj.insert("type".into(), json!("progress"));
                    Value::Object(obj)
                }
            };
            let _ = writeln!(std::io::stderr(), "{}", json_line(&event));
            return;
        }
        let pct = p.fraction_percent().floor() as i32;
        let stage_changed = self.last_stage != Some(p.stage);
        if !stage_changed && pct == self.last_pct {
            return;
        }
        self.last_pct = pct;
        self.last_stage = Some(p.stage);
        let line = if p.stage == Stage::Done {
            format!(
                " 100% · 完成 · 共输出 {} 帧 · 用时 {}",
                p.output_frames_done,
                fmt_duration(p.elapsed_secs)
            )
        } else if p.stage == Stage::Preparing {
            "  准备中 · 读取视频信息与模型…".to_string()
        } else if p.stage == Stage::Finalizing {
            "  收尾中 · 正在校验并写入文件…".to_string()
        } else {
            format!(
                " {:>3}% · {} · 已输出 {}/{} 帧 · {:.1} 帧/秒 · 还剩 {}",
                pct,
                p.stage.label_zh(),
                p.output_frames_done,
                p.output_frames_total_est,
                p.output_fps,
                p.eta_text()
            )
        };
        if self.tty {
            let _ = write!(std::io::stderr(), "\r\x1b[2K{line}");
            let _ = std::io::stderr().flush();
            self.line_open = true;
        } else {
            eprintln!("{line}");
        }
    }

    fn finish(&mut self) {
        if self.tty && self.line_open {
            eprintln!();
            self.line_open = false;
        }
    }
}

// ---------------------------------------------------------------------------
// 预检 / 运行路径
// ---------------------------------------------------------------------------

fn ensure_runtime_ready(ctx: &Ctx) -> Result<(), Fail> {
    if !ctx.runtime.is_file() {
        return Err(Fail::Msg(format!(
            "找不到 ONNX 运行库：{}\n把 onnxruntime.dll 放到绿色版 exe 同目录（或 {}），或用 --runtime 指定。",
            ctx.runtime.display(),
            paths::runtime_dir().display()
        )));
    }
    if !ctx.worker.is_file() {
        return Err(Fail::Msg(format!(
            "找不到推理进程程序：{}\n请确认 dxvideo-worker.exe 与 dxvideo-cli.exe 在同一目录，或用 --worker 指定路径。",
            ctx.worker.display()
        )));
    }
    Ok(())
}

fn run_paths(ctx: &Ctx, o: &RunOpts) -> RunPaths {
    RunPaths {
        ffmpeg: ctx.ffmpeg.clone(),
        ffprobe: ctx.ffprobe.clone(),
        worker_exe: ctx.worker.clone(),
        runtime_dll: ctx.runtime.clone(),
        device_id: ctx.device_id,
        request_timeout_secs: o.timeout.unwrap_or(180),
        max_worker_restarts: o.max_restarts.unwrap_or(2),
    }
}

fn plan_json(plan: &RunPlan) -> Value {
    serde_json::to_value(plan).unwrap_or_else(|_| json!({}))
}

// ---------------------------------------------------------------------------
// run
// ---------------------------------------------------------------------------

fn cmd_run(args: &[String], settings: &Settings) -> Result<(), Fail> {
    let o = parse_run_opts(args)?;
    if o.positionals.len() != 1 {
        return Err(Fail::Usage(if o.positionals.is_empty() {
            "run 需要指定一个视频文件".into()
        } else {
            format!("run 只接受一个视频文件（多余的参数：{}）", o.positionals[1])
        }));
    }
    let json_out = o.json_out.clone();
    let res = run_single(&o, settings);
    match res {
        Ok(report) => {
            if let Some(p) = &json_out {
                write_json_file(Path::new(p), &report)?;
            }
            if o.json {
                print_json_line(&report);
            }
            Ok(())
        }
        Err(e) => {
            if let Some(p) = &json_out {
                let v = json!({"type": "error", "ok": false, "error": e.error_value()});
                let _ = write_json_file(Path::new(p), &v);
            }
            Err(e)
        }
    }
}

fn run_single(o: &RunOpts, settings: &Settings) -> Result<Value, Fail> {
    let catalog = Catalog::builtin().map_err(|e| Fail::Msg(e.to_string()))?;
    let store = PresetStore::load(&paths::presets_path()).map_err(|e| Fail::Msg(e.to_string()))?;
    let ctx = build_ctx(&o.shared, settings);
    let input = PathBuf::from(&o.positionals[0]);
    let plan = build_plan(o, &input, &ctx, &catalog, &store, settings)?;

    if o.dry_run {
        if !o.json {
            print_plan(&plan, &catalog);
            println!("（演练模式：未开始处理）");
        }
        return Ok(json!({
            "type": "plan",
            "ok": true,
            "dry_run": true,
            "card": plan.card,
            "preset_id": plan.preset.id,
            "preset_name": plan.preset.name,
            "recommendation": plan.recommendation,
            "plan": plan_json(&plan),
        }));
    }

    if !o.json {
        print_plan(&plan, &catalog);
    }
    ensure_runtime_ready(&ctx)?;

    let control = Control::new();
    let _ = CTRL_CONTROL.set(control.clone());
    if let Some(ms) = o.qa_cancel_after_ms {
        let c = control.clone();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(ms));
            c.cancel();
        });
    }
    if let Some(ms) = o.qa_pause_after_ms {
        let c = control.clone();
        let resume_at = o.qa_resume_after_ms;
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(ms));
            c.pause();
            if let Some(r) = resume_at {
                if r > ms {
                    std::thread::sleep(Duration::from_millis(r - ms));
                }
                c.resume();
            }
        });
    }
    let paths = run_paths(&ctx, o);
    let mut printer = ProgressPrinter::new(o.json_progress);
    let result = run_pipeline(&plan.job, &paths, &control, &mut |p| printer.on_progress(p));
    printer.finish();

    match result {
        Ok(summary) => {
            if !o.json {
                print_summary(&summary);
            }
            Ok(json!({
                "type": "result",
                "ok": true,
                "dry_run": false,
                "card": plan.card,
                "preset_id": plan.preset.id,
                "preset_name": plan.preset.name,
                "recommendation": plan.recommendation,
                "plan": plan_json(&plan),
                "summary": summary,
            }))
        }
        Err(e) => Err(Fail::Engine(e)),
    }
}

fn print_summary(s: &RunSummary) {
    println!();
    println!("完成");
    println!("输出  {}", s.output_path);
    println!(
        "结果  {}×{} · {:.2} 帧/秒 · 共 {} 帧（输入 {} 帧）",
        s.output_width, s.output_height, s.output_fps, s.output_frames, s.input_frames
    );
    if !s.video_encoder.is_empty() {
        println!("编码  {}", encoder_display_zh(&s.video_encoder));
    }
    if let Some(v) = &s.verification {
        println!(
            "校验  {} 通过（{}×{} · {:.2} 帧/秒 · {:.2} 秒 · {}）",
            v.mode,
            v.width,
            v.height,
            v.fps,
            v.duration_secs,
            if v.audio_present {
                format!("音频 {:.2} 秒、同步", v.audio_duration_secs.unwrap_or(0.0))
            } else {
                "无音频".into()
            }
        );
    }
    println!(
        "耗时  {}（{:.1} 输出帧/秒）",
        fmt_duration(s.elapsed_secs),
        s.output_frames as f64 / s.elapsed_secs.max(1e-6)
    );
    if s.scene_cuts > 0 {
        println!(
            "切镜  {} 处硬切：已跳过跨镜头插帧，改成复制帧避免重影",
            s.scene_cuts
        );
    }
    if s.worker_restarts > 0 {
        println!(
            "恢复  推理进程异常重启 {} 次，已自动重试成功",
            s.worker_restarts
        );
    }
}

// ---------------------------------------------------------------------------
// batch：批量任务清单、逐视频状态、失败重试、已完成跳过
// ---------------------------------------------------------------------------

#[derive(Debug, Clone)]
struct BatchItem {
    index: usize,
    id: String,
    input: PathBuf,
    out: Option<PathBuf>,
    out_dir: Option<PathBuf>,
}

fn default_schema1() -> u32 {
    1
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct BatchStateItem {
    input: String,
    output: String,
    /// done / failed / processing
    status: String,
    #[serde(default)]
    attempts: u32,
    #[serde(default)]
    error: Option<Value>,
    #[serde(default)]
    output_size_bytes: Option<u64>,
    #[serde(default)]
    updated_at: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct BatchState {
    #[serde(default = "default_schema1")]
    schema: u32,
    #[serde(default)]
    updated_at: u64,
    #[serde(default)]
    items: BTreeMap<String, BatchStateItem>,
}

impl Default for BatchState {
    fn default() -> Self {
        Self {
            schema: 1,
            updated_at: 0,
            items: BTreeMap::new(),
        }
    }
}

fn state_key(input: &Path) -> String {
    fs::canonicalize(input)
        .unwrap_or_else(|_| input.to_path_buf())
        .to_string_lossy()
        .into_owned()
}

fn load_state(path: &Path) -> Result<BatchState, Fail> {
    if !path.exists() {
        return Ok(BatchState::default());
    }
    let text = fs::read_to_string(path)
        .map_err(|e| Fail::Msg(format!("读取状态文件失败 {}：{e}", path.display())))?;
    let text = text.strip_prefix('\u{feff}').unwrap_or(&text);
    let st: BatchState = serde_json::from_str(text).map_err(|e| {
        Fail::Msg(format!(
            "状态文件无法解析 {}：{e}；可删除它后重新运行（已完成视频会按输出文件校验结果识别）",
            path.display()
        ))
    })?;
    if st.schema != 1 {
        return Err(Fail::Msg(format!(
            "状态文件 schema 为 {}，当前只支持 1：{}",
            st.schema,
            path.display()
        )));
    }
    Ok(st)
}

fn save_state(path: &Path, state: &mut BatchState) -> Result<(), Fail> {
    state.updated_at = now_unix();
    let text = serde_json::to_string_pretty(state)
        .map_err(|e| Fail::Msg(format!("状态序列化失败：{e}")))?;
    write_text_atomic(path, &text)
        .map_err(|e| Fail::Msg(format!("写入状态文件失败 {}：{e}", path.display())))
}

fn parse_manifest_text(text: &str, base: &Path, json_hint: bool) -> Result<Vec<BatchItem>, Fail> {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let trimmed = text.trim_start();
    let is_json = json_hint || trimmed.starts_with('[') || trimmed.starts_with('{');
    let resolve = |s: &str| -> PathBuf {
        let p = PathBuf::from(s.trim());
        if p.is_absolute() {
            p
        } else {
            base.join(p)
        }
    };
    let mut items: Vec<BatchItem> = Vec::new();
    if is_json {
        let v: Value = serde_json::from_str(text)
            .map_err(|e| Fail::Msg(format!("清单 JSON 解析失败：{e}")))?;
        let arr: &Vec<Value> = match &v {
            Value::Array(a) => a,
            Value::Object(o) => o
                .get("jobs")
                .or_else(|| o.get("inputs"))
                .or_else(|| o.get("videos"))
                .and_then(Value::as_array)
                .ok_or_else(|| {
                    Fail::Msg("清单 JSON 需要是数组，或对象里含 jobs / inputs / videos 数组".into())
                })?,
            _ => return Err(Fail::Msg("清单 JSON 需要是数组或对象".into())),
        };
        for (i, el) in arr.iter().enumerate() {
            let (input_s, out_s, dir_s, id_s) = match el {
                Value::String(s) => (s.clone(), None, None, None),
                Value::Object(obj) => {
                    let input_s = obj
                        .get("input")
                        .or_else(|| obj.get("path"))
                        .or_else(|| obj.get("video"))
                        .and_then(Value::as_str)
                        .ok_or_else(|| Fail::Msg(format!("清单第 {} 项缺少 input", i + 1)))?
                        .to_string();
                    let out_s = obj
                        .get("out")
                        .or_else(|| obj.get("output"))
                        .and_then(Value::as_str)
                        .map(str::to_string);
                    let dir_s = obj
                        .get("out_dir")
                        .or_else(|| obj.get("output_dir"))
                        .and_then(Value::as_str)
                        .map(str::to_string);
                    let id_s = obj.get("id").map(|v| match v {
                        Value::String(s) => s.clone(),
                        other => other.to_string(),
                    });
                    (input_s, out_s, dir_s, id_s)
                }
                _ => {
                    return Err(Fail::Msg(format!(
                        "清单第 {} 项格式不支持（需要路径字符串或对象）",
                        i + 1
                    )))
                }
            };
            let input_s = input_s.trim();
            if input_s.is_empty() {
                return Err(Fail::Msg(format!("清单第 {} 项 input 为空", i + 1)));
            }
            items.push(BatchItem {
                index: i,
                id: id_s.unwrap_or_else(|| format!("{}", i + 1)),
                input: resolve(input_s),
                out: out_s.filter(|s| !s.trim().is_empty()).map(|s| resolve(&s)),
                out_dir: dir_s.filter(|s| !s.trim().is_empty()).map(|s| resolve(&s)),
            });
        }
    } else {
        let mut n = 0usize;
        for raw in text.lines() {
            let line = raw.trim().trim_matches('"').trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            n += 1;
            items.push(BatchItem {
                index: items.len(),
                id: format!("{n}"),
                input: resolve(line),
                out: None,
                out_dir: None,
            });
        }
    }
    if items.is_empty() {
        return Err(Fail::Msg("清单里没有视频".into()));
    }
    Ok(items)
}

fn parse_manifest(path: &Path) -> Result<Vec<BatchItem>, Fail> {
    let bytes =
        fs::read(path).map_err(|e| Fail::Msg(format!("读取清单失败 {}：{e}", path.display())))?;
    let text = String::from_utf8(bytes)
        .map_err(|_| Fail::Msg(format!("清单不是合法的 UTF-8 文本：{}", path.display())))?;
    let base = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let json_hint = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.eq_ignore_ascii_case("json"))
        .unwrap_or(false);
    parse_manifest_text(&text, base, json_hint)
}

/// 校验已存在的输出文件（用于“状态丢失但输出已存在”时判断是否已完成）。
fn verify_existing_output(
    ctx: &Ctx,
    plan: &RunPlan,
    verify: VerifyMode,
) -> Result<VerificationReport, String> {
    let mode = if verify == VerifyMode::Off {
        VerifyMode::Basic
    } else {
        verify
    };
    let input_detail = probe_detail(&ctx.ffprobe, &plan.job.input).map_err(|e| e.to_string())?;
    let audio_expected = if plan.job.audio_mode != AudioMode::None && input_detail.media.has_audio {
        expected_audio_secs(&input_detail, plan.job.trim_start, plan.job.trim_duration)
    } else {
        None
    };
    // 容器里记录了帧数时优先用它（容器缺 nb_frames 时退回计划估算值）
    let existing_nb = probe_detail(&ctx.ffprobe, &plan.output)
        .ok()
        .and_then(|d| d.media.nb_frames)
        .filter(|n| *n > 0);
    let frames = existing_nb.unwrap_or(plan.output_frames_est);
    let w_enc = plan.output_width + plan.output_width % 2;
    let h_enc = plan.output_height + plan.output_height % 2;
    let expect = VerifyExpect {
        width: w_enc,
        height: h_enc,
        fps: plan.output_fps,
        output_frames: frames,
        video_duration_secs: frames as f64 / plan.output_fps.max(1e-6),
        audio_duration_secs: audio_expected,
        max_frames: plan.job.max_frames.is_some(),
    };
    verify_output(&ctx.ffmpeg, &ctx.ffprobe, &plan.output, &expect, mode).map_err(|e| e.to_string())
}

fn cmd_batch(args: &[String], settings: &Settings) -> Result<i32, Fail> {
    let o = parse_run_opts(args)?;
    if o.positionals.len() != 1 {
        return Err(Fail::Usage(
            "用法：dxvideo-cli batch <清单文件> [选项]（清单为 .txt 或 .json）".into(),
        ));
    }
    if o.out.is_some() {
        return Err(Fail::Usage(
            "batch 不支持 --out（多个视频会互相覆盖）；请在清单条目里写 out，或用 --out-dir".into(),
        ));
    }
    let manifest = PathBuf::from(&o.positionals[0]);
    let items = parse_manifest(&manifest)?;
    let state_path = o
        .state
        .as_ref()
        .filter(|s| !s.trim().is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| manifest.with_extension("state.json"));
    let json_out = o.json_out.clone();
    let json_out_path = json_out.as_ref().map(PathBuf::from);
    let res = run_batch(
        &o,
        settings,
        &manifest,
        &items,
        &state_path,
        json_out_path.as_deref(),
    );
    match res {
        Ok(code) => Ok(code),
        Err(e) => {
            if let Some(p) = &json_out {
                let v = json!({"type": "error", "ok": false, "error": e.error_value()});
                let _ = write_json_file(Path::new(p), &v);
            }
            Err(e)
        }
    }
}

fn run_batch(
    o: &RunOpts,
    settings: &Settings,
    manifest: &Path,
    items: &[BatchItem],
    state_path: &Path,
    json_out: Option<&Path>,
) -> Result<i32, Fail> {
    let catalog = Catalog::builtin().map_err(|e| Fail::Msg(e.to_string()))?;
    let store = PresetStore::load(&paths::presets_path()).map_err(|e| Fail::Msg(e.to_string()))?;
    let ctx = build_ctx(&o.shared, settings);
    let mut state = load_state(state_path)?;
    let control = Control::new();
    let _ = CTRL_CONTROL.set(control.clone());
    if !o.dry_run {
        ensure_runtime_ready(&ctx)?;
    }
    let t0 = std::time::Instant::now();
    let total = items.len();
    let mut results: Vec<Value> = Vec::with_capacity(total);
    let (mut done_n, mut skipped_n, mut failed_n) = (0usize, 0usize, 0usize);
    let mut cancelled = false;

    if o.json {
        print_json_line(&json!({
            "type": "batch_start",
            "ok": true,
            "dry_run": o.dry_run,
            "total": total,
            "manifest": manifest,
            "state_file": state_path,
        }));
    } else {
        println!(
            "批量任务：{} 个视频（清单 {}）{}",
            total,
            manifest.display(),
            if o.dry_run { " · 演练模式" } else { "" }
        );
    }

    for item in items {
        if control.is_cancelled() {
            cancelled = true;
            break;
        }
        let mut io = o.clone();
        io.positionals = vec![item.input.to_string_lossy().into_owned()];
        io.out = item.out.as_ref().map(|p| p.to_string_lossy().into_owned());
        if let Some(d) = &item.out_dir {
            io.out_dir = Some(d.to_string_lossy().into_owned());
        }
        io.batch_mode = true;
        io.dry_run = o.dry_run;
        let key = state_key(&item.input);
        let label = format!("[{}/{}] {}", item.index + 1, total, item.id);

        // —— 生成方案（失败直接记为 failed，继续下一个） ——
        let plan = match build_plan(&io, &item.input, &ctx, &catalog, &store, settings) {
            Ok(p) => p,
            Err(e) => {
                failed_n += 1;
                let err = e.error_value();
                if !o.dry_run {
                    let prev_attempts = state.items.get(&key).map(|s| s.attempts).unwrap_or(0);
                    state.items.insert(
                        key.clone(),
                        BatchStateItem {
                            input: item.input.to_string_lossy().into_owned(),
                            output: String::new(),
                            status: "failed".into(),
                            attempts: prev_attempts,
                            error: Some(err.clone()),
                            output_size_bytes: None,
                            updated_at: now_unix(),
                        },
                    );
                    let _ = save_state(state_path, &mut state);
                }
                let r = json!({
                    "type": "item_result",
                    "index": item.index,
                    "id": item.id,
                    "input": item.input,
                    "status": "failed",
                    "attempts": 0,
                    "error": err,
                });
                if o.json {
                    print_json_line(&r);
                } else {
                    println!(
                        "{label} · 方案失败：{}",
                        e.error_value()["message"].as_str().unwrap_or("未知错误")
                    );
                }
                results.push(r);
                continue;
            }
        };

        if o.dry_run {
            let r = json!({
                "type": "item_result",
                "index": item.index,
                "id": item.id,
                "input": item.input,
                "output": plan.output,
                "status": "planned",
                "plan": plan_json(&plan),
            });
            if o.json {
                print_json_line(&r);
            } else {
                println!(
                    "{label} · {} → {}×{} · {:.2} 帧/秒 · 预计 {} 帧 · {}",
                    item.input.display(),
                    plan.output_width,
                    plan.output_height,
                    plan.output_fps,
                    plan.output_frames_est,
                    plan.output.display()
                );
            }
            results.push(r);
            continue;
        }

        let prior = state.items.get(&key).cloned();
        let prior_attempts = prior.as_ref().map(|s| s.attempts).unwrap_or(0);
        let out_path = plan.output.clone();

        // —— 1) 已完成跳过 ——
        if !o.force {
            if let Some(si) = &prior {
                let same_out = Path::new(&si.output) == out_path.as_path();
                let size_ok = match (si.output_size_bytes, fs::metadata(&out_path).ok()) {
                    (Some(expected), Some(md)) => md.len() == expected,
                    (None, Some(md)) => md.len() > 0,
                    (_, None) => false,
                };
                if si.status == "done" && same_out && size_ok {
                    skipped_n += 1;
                    let r = json!({
                        "type": "item_result",
                        "index": item.index,
                        "id": item.id,
                        "input": item.input,
                        "output": out_path,
                        "status": "skipped",
                        "reason": "already_done",
                        "attempts": si.attempts,
                        "output_size_bytes": fs::metadata(&out_path).ok().map(|m| m.len()),
                    });
                    if o.json {
                        print_json_line(&r);
                    } else {
                        println!("{label} · 已完成，跳过 → {}", out_path.display());
                    }
                    results.push(r);
                    continue;
                }
            }
        }

        // —— 2) 输出已存在（无 done 记录）：先校验，通过则收编为已完成；否则按需覆盖或报错 ——
        if out_path.exists() {
            let ours = prior.is_some();
            if o.force || ours {
                if let Err(e) = fs::remove_file(&out_path) {
                    failed_n += 1;
                    let ev = error_obj(
                        "output_remove_failed",
                        format!("无法覆盖已有输出文件 {}：{e}", out_path.display()),
                        None,
                        false,
                    );
                    let r = json!({
                        "type": "item_result",
                        "index": item.index, "id": item.id, "input": item.input,
                        "output": out_path, "status": "failed", "attempts": 0, "error": ev,
                    });
                    if o.json {
                        print_json_line(&r);
                    } else {
                        println!("{label} · 失败：无法覆盖已有输出 {}", out_path.display());
                    }
                    results.push(r);
                    continue;
                }
            } else {
                match verify_existing_output(&ctx, &plan, plan.job.verify) {
                    Ok(vr) => {
                        // 已有输出通过校验：收编为已完成并跳过
                        state.items.insert(
                            key.clone(),
                            BatchStateItem {
                                input: item.input.to_string_lossy().into_owned(),
                                output: out_path.to_string_lossy().into_owned(),
                                status: "done".into(),
                                attempts: prior_attempts,
                                error: None,
                                output_size_bytes: fs::metadata(&out_path).ok().map(|m| m.len()),
                                updated_at: now_unix(),
                            },
                        );
                        let _ = save_state(state_path, &mut state);
                        skipped_n += 1;
                        let r = json!({
                            "type": "item_result",
                            "index": item.index,
                            "id": item.id,
                            "input": item.input,
                            "output": out_path,
                            "status": "skipped",
                            "reason": "existing_valid",
                            "attempts": prior_attempts,
                            "verification": vr,
                            "output_size_bytes": fs::metadata(&out_path).ok().map(|m| m.len()),
                        });
                        if o.json {
                            print_json_line(&r);
                        } else {
                            println!(
                                "{label} · 已有输出通过校验，视为已完成，跳过 → {}",
                                out_path.display()
                            );
                        }
                        results.push(r);
                        continue;
                    }
                    Err(detail) => {
                        failed_n += 1;
                        let ev = error_obj(
                            "output_exists",
                            format!("输出文件已存在但校验未通过（{detail}）；加 --force 覆盖，或删除该文件后重试"),
                            Some(detail),
                            false,
                        );
                        if !o.dry_run {
                            state.items.insert(
                                key.clone(),
                                BatchStateItem {
                                    input: item.input.to_string_lossy().into_owned(),
                                    output: out_path.to_string_lossy().into_owned(),
                                    status: "failed".into(),
                                    attempts: prior_attempts,
                                    error: Some(ev.clone()),
                                    output_size_bytes: None,
                                    updated_at: now_unix(),
                                },
                            );
                            let _ = save_state(state_path, &mut state);
                        }
                        let r = json!({
                            "type": "item_result",
                            "index": item.index, "id": item.id, "input": item.input,
                            "output": out_path, "status": "failed", "attempts": 0, "error": ev,
                        });
                        if o.json {
                            print_json_line(&r);
                        } else {
                            println!(
                                "{label} · 失败：输出已存在但校验未通过；加 --force 覆盖 → {}",
                                out_path.display()
                            );
                        }
                        results.push(r);
                        continue;
                    }
                }
            }
        }

        // —— 3) 开始处理（失败自动重试） ——
        if !o.json {
            println!(
                "{label} · {} → {}×{} · {:.2} 帧/秒 · 预计 {} 帧",
                item.input.display(),
                plan.output_width,
                plan.output_height,
                plan.output_fps,
                plan.output_frames_est
            );
        }
        let max_attempts = 1u32 + o.retry.unwrap_or(1);
        let paths = run_paths(&ctx, o);
        let mut final_err: Option<Fail> = None;
        let mut attempts_this_run = 0u32;
        let mut summary_out: Option<RunSummary> = None;
        for attempt in 1..=max_attempts {
            if control.is_cancelled() {
                cancelled = true;
                break;
            }
            attempts_this_run = attempt;
            state.items.insert(
                key.clone(),
                BatchStateItem {
                    input: item.input.to_string_lossy().into_owned(),
                    output: out_path.to_string_lossy().into_owned(),
                    status: "processing".into(),
                    attempts: prior_attempts + attempt,
                    error: None,
                    output_size_bytes: None,
                    updated_at: now_unix(),
                },
            );
            let _ = save_state(state_path, &mut state);
            let mut printer = ProgressPrinter::with_item(o.json_progress, item.index, &item.id);
            let result = run_pipeline(&plan.job, &paths, &control, &mut |p| printer.on_progress(p));
            printer.finish();
            match result {
                Ok(summary) => {
                    summary_out = Some(summary);
                    final_err = None;
                    break;
                }
                Err(e) => {
                    let retryable = e.retryable();
                    let is_cancel = matches!(e, EngineError::Cancelled);
                    final_err = Some(Fail::Engine(e));
                    if is_cancel {
                        cancelled = true;
                        break;
                    }
                    if !retryable || attempt == max_attempts {
                        break;
                    }
                    if !o.json {
                        println!(
                            "  第 {} 次失败，稍等后重试：{}",
                            attempt,
                            final_err
                                .as_ref()
                                .map(|e| e.error_value()["message"]
                                    .as_str()
                                    .unwrap_or("")
                                    .to_string())
                                .unwrap_or_default()
                        );
                    }
                    std::thread::sleep(Duration::from_millis(400));
                }
            }
        }

        if cancelled {
            let r = json!({
                "type": "item_result",
                "index": item.index, "id": item.id, "input": item.input,
                "output": out_path, "status": "cancelled",
                "attempts": attempts_this_run,
                "error": error_obj("cancelled", "已取消，没有生成文件。", None, false),
            });
            if o.json {
                print_json_line(&r);
            } else {
                println!("{label} · 已取消");
            }
            results.push(r);
            break;
        }

        match (summary_out, final_err) {
            (Some(summary), _) => {
                done_n += 1;
                let out_meta_size = fs::metadata(&out_path).ok().map(|m| m.len());
                state.items.insert(
                    key.clone(),
                    BatchStateItem {
                        input: item.input.to_string_lossy().into_owned(),
                        output: out_path.to_string_lossy().into_owned(),
                        status: "done".into(),
                        attempts: prior_attempts + attempts_this_run,
                        error: None,
                        output_size_bytes: out_meta_size,
                        updated_at: now_unix(),
                    },
                );
                let _ = save_state(state_path, &mut state);
                let r = json!({
                    "type": "item_result",
                    "index": item.index,
                    "id": item.id,
                    "input": item.input,
                    "output": out_path,
                    "status": "done",
                    "attempts": attempts_this_run,
                    "output_size_bytes": out_meta_size,
                    "summary": summary,
                });
                if o.json {
                    print_json_line(&r);
                } else {
                    println!(
                        "  完成（第 {} 次尝试，用时 {}）→ {}",
                        attempts_this_run,
                        fmt_duration(summary.elapsed_secs),
                        out_path.display()
                    );
                }
                results.push(r);
            }
            (None, Some(err)) => {
                failed_n += 1;
                let ev = err.error_value();
                state.items.insert(
                    key.clone(),
                    BatchStateItem {
                        input: item.input.to_string_lossy().into_owned(),
                        output: out_path.to_string_lossy().into_owned(),
                        status: "failed".into(),
                        attempts: prior_attempts + attempts_this_run,
                        error: Some(ev.clone()),
                        output_size_bytes: None,
                        updated_at: now_unix(),
                    },
                );
                let _ = save_state(state_path, &mut state);
                let r = json!({
                    "type": "item_result",
                    "index": item.index,
                    "id": item.id,
                    "input": item.input,
                    "output": out_path,
                    "status": "failed",
                    "attempts": attempts_this_run,
                    "error": ev,
                });
                if o.json {
                    print_json_line(&r);
                } else {
                    let msg = ev["message"].as_str().unwrap_or("处理失败");
                    let detail = ev["detail"].as_str().unwrap_or("");
                    println!(
                        "  失败（尝试 {} 次）：{}{}",
                        attempts_this_run,
                        msg,
                        if detail.is_empty() {
                            String::new()
                        } else {
                            format!("（{detail}）")
                        }
                    );
                }
                results.push(r);
            }
            (None, None) => {}
        }
    }

    let elapsed = t0.elapsed().as_secs_f64();
    let ok = failed_n == 0 && !cancelled;
    let report = json!({
        "type": "batch_result",
        "ok": ok,
        "dry_run": o.dry_run,
        "cancelled": cancelled,
        "total": total,
        "done": done_n,
        "skipped": skipped_n,
        "failed": failed_n,
        "succeeded": done_n + skipped_n,
        "elapsed_secs": elapsed,
        "manifest": manifest,
        "state_file": state_path,
        "results": results,
    });
    if let Some(p) = json_out {
        write_json_file(p, &report)?;
    }
    if o.json {
        print_json_line(&report);
    } else {
        println!();
        println!(
            "批量{}：共 {} 个 · 成功 {} · 跳过 {} · 失败 {} · 用时 {}",
            if o.dry_run { "演练" } else { "完成" },
            total,
            done_n,
            skipped_n,
            failed_n,
            fmt_duration(elapsed)
        );
        if !o.dry_run {
            println!("状态文件  {}", state_path.display());
        }
        let failed_ids: Vec<String> = results
            .iter()
            .filter(|r| r["status"] == "failed")
            .map(|r| {
                format!(
                    "{}（{}）",
                    r["id"].as_str().unwrap_or("?"),
                    r["error"]["message"].as_str().unwrap_or("失败")
                )
            })
            .collect();
        if !failed_ids.is_empty() {
            println!("失败项：{}", failed_ids.join("；"));
        }
    }
    if cancelled {
        Ok(130)
    } else if failed_n > 0 {
        Ok(1)
    } else {
        Ok(0)
    }
}

// ---------------------------------------------------------------------------
// presets / models / doctor
// ---------------------------------------------------------------------------

fn cmd_presets(args: &[String]) -> Result<(), Fail> {
    let sub = args.first().map(String::as_str).unwrap_or("list");
    if !matches!(sub, "list" | "ls") {
        return Err(Fail::Usage("目前只支持 presets list".into()));
    }
    let json_out = args.iter().any(|a| a == "--json");
    let path = paths::presets_path();
    let store = PresetStore::load(&path).map_err(|e| Fail::Msg(e.to_string()))?;
    let builtins = builtin_presets();
    if json_out {
        print_json_line(&json!({
            "type": "presets",
            "ok": true,
            "user_presets_path": path.to_string_lossy(),
            "builtin": builtins,
            "user": store.presets,
        }));
        return Ok(());
    }
    let catalog = Catalog::builtin().map_err(|e| Fail::Msg(e.to_string()))?;
    let describe = |p: &Preset| -> String {
        let up = p
            .upscale_model
            .as_deref()
            .and_then(|id| catalog.get(id).ok())
            .map(|m| format!("{}（{}）", m.name, m.id))
            .unwrap_or_else(|| "—".into());
        let ip = p
            .interp_model
            .as_deref()
            .and_then(|id| catalog.get(id).ok())
            .map(|m| format!("{}（{}）", m.name, m.id))
            .unwrap_or_else(|| "—".into());
        format!(
            "放大 {up} ｜ 补帧 {ip} ｜ crf {} / {} ｜ 后缀 {} ｜ 音频 {}",
            p.crf,
            p.encoder_preset,
            p.output_suffix,
            audio_text(p.audio_mode)
        )
    };
    println!("内置预设（只读）");
    for p in &builtins {
        println!("  {:<12} {:<8} {}", p.id, p.name, p.description);
        println!("               {}", describe(p));
    }
    println!("\n用户预设（{}）", path.display());
    if store.presets.is_empty() {
        println!("  （空）");
    } else {
        for p in &store.presets {
            let issues = p.validate(&catalog);
            println!("  {:<12} {:<8} {}", p.id, p.name, p.description);
            println!("               {}", describe(p));
            if !issues.is_empty() {
                println!("               注意：{}", issues.join("；"));
            }
        }
    }
    Ok(())
}

fn cmd_models(args: &[String], settings: &Settings) -> Result<(), Fail> {
    let sub = args.first().map(String::as_str).unwrap_or("list");
    let mut shared = SharedOpts::default();
    let mut json_out = false;
    let mut positional: Vec<String> = Vec::new();
    let mut i = 0;
    let rest = if args.is_empty() { args } else { &args[1..] };
    while i < rest.len() {
        let a = rest[i].as_str();
        if take_shared(a, rest, &mut i, &mut shared)? {
        } else if a == "--json" {
            json_out = true;
        } else if a.starts_with("--") {
            return Err(Fail::Usage(format!("models 不认识选项 {a}")));
        } else {
            positional.push(rest[i].clone());
        }
        i += 1;
    }
    let models_dir = resolve_models_dir(&shared, settings);
    let catalog = Catalog::builtin().map_err(|e| Fail::Msg(e.to_string()))?;

    match sub {
        "list" | "ls" => {
            let mut items = Vec::new();
            let mut ready_ok = 0usize;
            let mut ready_total = 0usize;
            for m in &catalog.models {
                let st = model_status(&models_dir, m);
                let ready = m.is_ready();
                if ready {
                    ready_total += 1;
                    if st.state == ModelFileState::Ready {
                        ready_ok += 1;
                    }
                }
                items.push(json!({
                    "id": m.id,
                    "name": m.name,
                    "role": m.role,
                    "kind": m.kind,
                    "scale": m.scale,
                    "verified": ready,
                    "state": st.state,
                    "state_label": model_state_label(st.state),
                    "path": st.path,
                    "detail": st.detail,
                    "size_bytes": m.size_bytes,
                    "source": m.source,
                    "license": m.license,
                }));
            }
            if json_out {
                print_json_line(&json!({
                    "type": "models",
                    "ok": true,
                    "models_dir": models_dir.to_string_lossy(),
                    "installed": ready_ok,
                    "verified": ready_total,
                    "models": items,
                }));
            } else {
                println!(
                    "{:<10} {:<20} {:<8} {:<10} 名称",
                    "状态", "模型 ID", "倍率", "大小"
                );
                for m in &catalog.models {
                    let st = model_status(&models_dir, m);
                    let scale = match (m.kind, m.scale) {
                        (dxvideo_core::ModelKind::Upscale, Some(s)) => format!("×{s}"),
                        (dxvideo_core::ModelKind::Interp, _) => "×2 帧".into(),
                        _ => "—".into(),
                    };
                    let size = m.size_bytes.map(fmt_bytes).unwrap_or_else(|| "—".into());
                    println!(
                        "{:<10} {:<20} {:<8} {:<10} {}",
                        model_state_label(st.state),
                        m.id,
                        scale,
                        size,
                        m.name
                    );
                }
                println!("\n模型目录  {}", models_dir.display());
                println!(
                    "已验证模型已安装 {ready_ok}/{ready_total} 个；其余 {} 个模型尚未导出 ONNX（待验证）。",
                    catalog.models.len().saturating_sub(ready_total)
                );
                if ready_ok < ready_total {
                    println!(
                        "提示：绿色版请确认 models/ 与 exe 在同一目录；也可用 --models-dir 指定。"
                    );
                }
            }
            Ok(())
        }
        "import" => {
            if positional.len() != 2 {
                return Err(Fail::Usage(
                    "用法：models import <模型id> <本地onnx文件>".into(),
                ));
            }
            let spec = catalog
                .get(&positional[0])
                .map_err(|e| Fail::Msg(e.to_string()))?;
            if !spec.is_ready() {
                return Err(Fail::Msg(format!(
                    "模型 {} 尚未验证（没有固定 sha256），不能导入",
                    spec.id
                )));
            }
            let src = PathBuf::from(&positional[1]);
            let mut last_decile = 0u32;
            let dest = import_model(&src, &models_dir, spec, |done, total| {
                let pct = (done * 100).checked_div(total).map_or(100, |v| v as u32);
                if pct / 10 != last_decile || pct == 100 {
                    last_decile = pct / 10;
                    eprint!("\r校验并导入中 {pct:>3}%");
                    let _ = std::io::stderr().flush();
                }
            })
            .map_err(|e| Fail::Msg(e.to_string()))?;
            eprintln!();
            if json_out {
                print_json_line(&json!({
                    "type": "models_import",
                    "ok": true,
                    "id": spec.id,
                    "path": dest,
                    "sha256": spec.sha256,
                }));
            } else {
                println!("已安装  {} → {}", spec.id, dest.display());
                println!(
                    "校验    sha256 通过（{}）",
                    spec.sha256.as_deref().unwrap_or("")
                );
            }
            Ok(())
        }
        "fetch" | "download" => {
            if positional.len() != 1 {
                return Err(Fail::Usage("用法：models fetch <模型id>".into()));
            }
            let spec = catalog
                .get(&positional[0])
                .map_err(|e| Fail::Msg(e.to_string()))?;
            if !spec.is_ready() {
                return Err(Fail::Msg(format!("模型 {} 尚未验证，不能下载", spec.id)));
            }
            let mut last_pct = u32::MAX;
            let dest = download_model(&models_dir, spec, |done, total| {
                let pct = (done * 100).checked_div(total).map_or(0, |v| v as u32);
                if pct != last_pct {
                    last_pct = pct;
                    eprint!("\r下载中 {pct:>3}%  {}", fmt_bytes(done));
                    let _ = std::io::stderr().flush();
                }
            })
            .map_err(|e| Fail::Msg(e.to_string()))?;
            eprintln!();
            if json_out {
                print_json_line(&json!({
                    "type": "models_fetch",
                    "ok": true,
                    "id": spec.id,
                    "path": dest,
                }));
            } else {
                println!("已下载并校验  {} → {}", spec.id, dest.display());
            }
            Ok(())
        }
        other => Err(Fail::Usage(format!(
            "models 未知子命令「{other}」，可用：list / import / fetch"
        ))),
    }
}

fn model_state_label(s: ModelFileState) -> &'static str {
    match s {
        ModelFileState::Ready => "已安装",
        ModelFileState::Missing => "未安装",
        ModelFileState::Corrupt => "校验失败",
        ModelFileState::NotReady => "待验证",
    }
}

fn cmd_doctor(args: &[String], settings: &Settings) -> Result<(), Fail> {
    let mut o = SharedOpts::default();
    let mut json_out = false;
    let mut i = 0;
    while i < args.len() {
        let a = args[i].as_str();
        if take_shared(a, args, &mut i, &mut o)? {
        } else if a == "--json" {
            json_out = true;
        } else if a.starts_with("--") {
            return Err(Fail::Usage(format!("doctor 不认识选项 {a}")));
        } else {
            return Err(Fail::Usage(format!("doctor 不接受位置参数：{a}")));
        }
        i += 1;
    }
    let ctx = build_ctx(&o, settings);
    let ff = tool_version(&ctx.ffmpeg, &["-version"]);
    let fp = tool_version(&ctx.ffprobe, &["-version"]);
    let catalog = Catalog::builtin().map_err(|e| Fail::Msg(e.to_string()))?;
    let mut models_json = Vec::new();
    let mut models_ok = 0usize;
    let mut models_total = 0usize;
    for m in &catalog.models {
        let st = model_status(&ctx.models_dir, m);
        if m.is_ready() {
            models_total += 1;
            if st.state == ModelFileState::Ready {
                models_ok += 1;
            }
        }
        models_json.push(json!({
            "id": m.id,
            "name": m.name,
            "state": st.state,
            "state_label": model_state_label(st.state),
            "path": st.path,
            "detail": st.detail,
            "size_bytes": m.size_bytes,
        }));
    }
    let encoder = if ff.is_ok() {
        Some(resolve_video_encoder(&ctx.ffmpeg, "auto"))
    } else {
        None
    };
    let components_ok = ff.is_ok() && fp.is_ok() && ctx.runtime.is_file() && ctx.worker.is_file();
    if json_out {
        print_json_line(&json!({
            "type": "doctor",
            "ok": components_ok,
            "data_dir": paths::data_dir(),
            "ffmpeg": {"path": ctx.ffmpeg, "available": ff.as_ref().is_ok(), "version": ff.as_ref().ok(), "error": ff.as_ref().err()},
            "ffprobe": {"path": ctx.ffprobe, "available": fp.as_ref().is_ok(), "version": fp.as_ref().ok(), "error": fp.as_ref().err()},
            "runtime_dll": {"path": ctx.runtime, "available": ctx.runtime.is_file()},
            "worker": {"path": ctx.worker, "available": ctx.worker.is_file()},
            "device_id": ctx.device_id,
            "encoder": encoder,
            "models_dir": ctx.models_dir,
            "models_installed": models_ok,
            "models_verified": models_total,
            "models": models_json,
        }));
        return Ok(());
    }
    println!("DxVideo 运行环境检查");
    println!("  数据目录  {}", paths::data_dir().display());
    println!("  ffmpeg    {}", status_line(&ff, &ctx.ffmpeg));
    println!("  ffprobe   {}", status_line(&fp, &ctx.ffprobe));
    if ctx.runtime.is_file() {
        println!("  运行库    可用  {}", ctx.runtime.display());
    } else {
        println!(
            "  运行库    缺失  {}（把 onnxruntime.dll 放到 exe 同目录或 {}，或用 --runtime 指定）",
            ctx.runtime.display(),
            paths::runtime_dir().display()
        );
    }
    if ctx.worker.is_file() {
        println!("  推理进程  可用  {}", ctx.worker.display());
    } else {
        println!(
            "  推理进程  缺失  {}（请确认 dxvideo-worker.exe 与命令行程序在同一目录，或用 --worker 指定）",
            ctx.worker.display()
        );
    }
    println!("  设备序号  {}（DirectML：0 通常是独显）", ctx.device_id);
    if let Some(e) = &encoder {
        println!("  视频编码  {}（默认 auto）", encoder_display_zh(e));
    }
    println!(
        "  模型目录  {}（已安装 {}/{}）",
        ctx.models_dir.display(),
        models_ok,
        models_total
    );
    for m in &catalog.models {
        let st = model_status(&ctx.models_dir, m);
        let size = m.size_bytes.map(fmt_bytes).unwrap_or_else(|| "—".into());
        println!(
            "    {:<20} {:<6} {}  {}",
            m.id,
            model_state_label(st.state),
            size,
            m.name
        );
    }
    if !components_ok {
        println!("\n结论：核心组件还不齐，按上面的提示补齐后即可处理视频。");
    } else {
        println!("\n结论：核心组件已就绪，可以运行 run / batch 命令。");
    }
    Ok(())
}

fn tool_version(tool: &Path, args: &[&str]) -> Result<String, String> {
    let mut cmd = Command::new(tool);
    cmd.args(args)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    let out = cmd.output().map_err(|e| format!("启动失败：{e}"))?;
    if !out.status.success() {
        return Err(format!("退出码 {}", out.status.code().unwrap_or(-1)));
    }
    let text = String::from_utf8_lossy(&out.stdout);
    Ok(text.lines().next().unwrap_or("").trim().to_string())
}

fn status_line(res: &Result<String, String>, path: &Path) -> String {
    match res {
        Ok(v) => format!("可用  {}  （{}）", path.display(), v),
        Err(e) => format!("不可用  {}  （{e}）", path.display()),
    }
}

// ---------------------------------------------------------------------------
// 小工具
// ---------------------------------------------------------------------------

fn fmt_bytes(n: u64) -> String {
    const MB: f64 = 1024.0 * 1024.0;
    if n >= 1024 * 1024 * 1024 {
        format!("{:.2} GB", n as f64 / (MB * 1024.0))
    } else if n >= 1024 * 1024 {
        format!("{:.1} MB", n as f64 / MB)
    } else if n >= 1024 {
        format!("{:.1} KB", n as f64 / 1024.0)
    } else {
        format!("{n} B")
    }
}

fn fmt_duration(secs: f64) -> String {
    if !secs.is_finite() || secs < 0.0 {
        return "未知".into();
    }
    if secs < 60.0 {
        return format!("{secs:.1} 秒");
    }
    let s = secs.round() as u64;
    if s >= 3600 {
        format!("{} 小时 {} 分 {} 秒", s / 3600, (s % 3600) / 60, s % 60)
    } else {
        format!("{} 分 {} 秒", s / 60, s % 60)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn json_escape_is_ascii_and_roundtrips() {
        let v = json!({"type": "result", "message": "中文测试：完成 ✓", "n": 3});
        let line = json_line(&v);
        assert!(line.is_ascii(), "JSON 行应为纯 ASCII：{line}");
        assert!(line.contains("\\u4e2d\\u6587"));
        let back: Value = serde_json::from_str(&line).unwrap();
        assert_eq!(back["message"], "中文测试：完成 ✓");
        assert_eq!(back["n"], 3);
    }

    #[test]
    fn out_size_parsing_and_validation() {
        assert_eq!(
            parse_out_size("1920x1080").unwrap(),
            OutputSize::new(1920, 1080)
        );
        assert_eq!(
            parse_out_size("1920×1080").unwrap(),
            OutputSize::new(1920, 1080)
        );
        assert_eq!(
            parse_out_size(" 1280X720 ").unwrap(),
            OutputSize::new(1280, 720)
        );
        assert!(parse_out_size("1920*1080").is_ok());
        assert!(parse_out_size("1921x1080").is_err());
        assert!(parse_out_size("1920").is_err());
        assert!(parse_out_size("0x1080").is_err());
        assert!(parse_out_size("8192x4320").is_err());
        assert_eq!(parse_out_height("1080").unwrap(), 1080);
        assert!(parse_out_height("1081").is_err());
        assert!(parse_out_height("0").is_err());
    }

    #[test]
    fn manifest_txt_and_json_parse_relative_to_manifest() {
        let base = Path::new("D:/work/batch");
        let txt = "\u{feff}# 注释\n a.mp4 \n\n\"dir/b clip.mp4\"\n";
        let items = parse_manifest_text(txt, base, false).unwrap();
        assert_eq!(items.len(), 2);
        assert_eq!(items[0].input, PathBuf::from("D:/work/batch/a.mp4"));
        assert_eq!(
            items[1].input,
            PathBuf::from("D:/work/batch/dir/b clip.mp4")
        );
        assert_eq!(items[0].id, "1");

        let js = r#"{"jobs":[
            "v1.mp4",
            {"input":"sub/v2.mp4","out":"out/v2.mp4","id":"second"},
            {"path":"v3.mp4","out_dir":"out2"}
        ]}"#;
        let items = parse_manifest_text(js, base, true).unwrap();
        assert_eq!(items.len(), 3);
        assert_eq!(items[1].id, "second");
        assert_eq!(
            items[1].out.as_deref(),
            Some(Path::new("D:/work/batch/out/v2.mp4"))
        );
        assert_eq!(
            items[2].out_dir.as_deref(),
            Some(Path::new("D:/work/batch/out2"))
        );
        // 缺少 input 报错
        assert!(parse_manifest_text(r#"[{"out":"x.mp4"}]"#, base, true).is_err());
        assert!(parse_manifest_text("# only comment\n", base, false).is_err());
    }

    #[test]
    fn batch_state_roundtrip_and_atomic_write() {
        let dir = std::env::temp_dir().join(format!("dxvideo-cli-state-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("batch.state.json");
        let mut st = BatchState::default();
        st.items.insert(
            "k".into(),
            BatchStateItem {
                input: "a.mp4".into(),
                output: "a_clear.mp4".into(),
                status: "done".into(),
                attempts: 1,
                error: None,
                output_size_bytes: Some(123),
                updated_at: 1,
            },
        );
        save_state(&path, &mut st).unwrap();
        let loaded = load_state(&path).unwrap();
        assert_eq!(loaded.items["k"].status, "done");
        assert_eq!(loaded.items["k"].output_size_bytes, Some(123));
        // 状态文件是合法 UTF-8（无 BOM）
        let raw = fs::read(&path).unwrap();
        assert!(!raw.starts_with(&[0xEF, 0xBB, 0xBF]));
        assert!(std::str::from_utf8(&raw).is_ok());
    }
}
