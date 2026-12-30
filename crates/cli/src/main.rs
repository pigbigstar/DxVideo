//! DxVideo 命令行（P1 交付物）：不做界面，先把核心能力完整跑通、可验证。
//!
//! 命令：probe / run / presets list / models list|import|fetch / doctor

use std::io::{IsTerminal, Write};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::OnceLock;
use std::time::Duration;

use dxvideo_core::{
    builtin_presets, paths, preset_for_card, recommend, suggest_upscale_model, AudioMode, Card,
    Catalog, ContentHint, MediaInfo, Preset, PresetStore, Recommendation, Settings,
};
use dxvideo_engine::{
    encoder_display_zh, probe, resolve_output_path, resolve_video_encoder, run_pipeline, Control,
    EngineError, InterpModelConfig, PipelineJob, Progress, RunPaths, RunSummary, Stage,
    UpscaleModelConfig,
};
use dxvideo_inference::{
    download_model, ensure_model, ensure_upscale_variant, import_model, model_status,
    ModelFileState,
};
use serde::Serialize;

static CTRL_CONTROL: OnceLock<Control> = OnceLock::new();
static CANCEL_SENT: AtomicBool = AtomicBool::new(false);

enum Fail {
    Usage(String),
    Msg(String),
    Engine(EngineError),
}

impl From<EngineError> for Fail {
    fn from(e: EngineError) -> Self {
        Fail::Engine(e)
    }
}

impl Fail {
    fn report(self) -> i32 {
        match self {
            Fail::Usage(m) => {
                eprintln!("用法错误：{m}");
                2
            }
            Fail::Msg(m) => {
                eprintln!("错误：{m}");
                1
            }
            Fail::Engine(EngineError::Cancelled) => {
                eprintln!("已取消，没有生成文件。");
                130
            }
            Fail::Engine(e) => {
                eprintln!("错误：{}", e.user_message_zh());
                eprintln!("详情：{e}");
                1
            }
        }
    }
}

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
    if args.is_empty() || matches!(args[0].as_str(), "-h" | "--help" | "help") {
        print_help();
        return if args.is_empty() { 2 } else { 0 };
    }
    let (settings, setting_warn) = load_settings();
    if let Some(w) = setting_warn {
        eprintln!("提示：{w}");
    }
    let cmd = args[0].as_str();
    let rest = &args[1..];
    let res = match cmd {
        "probe" => cmd_probe(rest, &settings),
        "run" => cmd_run(rest, &settings),
        "presets" => cmd_presets(rest),
        "models" => cmd_models(rest, &settings),
        "doctor" => cmd_doctor(rest, &settings),
        "-V" | "--version" | "version" => {
            println!("dxvideo-cli {}", env!("CARGO_PKG_VERSION"));
            Ok(())
        }
        other => Err(Fail::Usage(format!(
            "未知命令「{other}」，用 --help 查看用法"
        ))),
    };
    match res {
        Ok(()) => 0,
        Err(e) => e.report(),
    }
}

fn print_help() {
    println!(
        "DxVideo — 本地高清放大 / 补帧（命令行版）

用法：dxvideo-cli <命令> [参数]

命令：
  probe <视频>                     读取视频信息
  run <视频> [选项]                处理视频（不写 --card/--preset 时自动推荐）
  presets list                     列出内置与用户预设
  models list                      列出模型与安装状态
  models import <模型id> <文件>    导入本地 ONNX 权重（校验 sha256）
  models fetch <模型id>            按清单地址下载模型（当前未配置地址时提示手动导入）
  doctor                           检查 ffmpeg / 运行库 / worker / 模型

run 常用选项：
  --card <clarity|smoothness|both>  直接指定「高清放大 / 补帧 / 一起做」
  --preset <id>                    使用指定预设（内置或用户预设）
  --content <auto|anime|live>      画面内容提示（影响超分模型选择）
  --out <文件>                     指定输出文件（已存在则拒绝覆盖）
  --out-dir <目录>                 指定输出目录（默认同输入目录或设置里的 output_dir）
  --audio <copy|aac|none>          覆盖音频处理方式
  --crf <0-51>                     覆盖编码质量（越小越清晰、文件越大）
  --encoder-preset <档位>          覆盖编码速度档（如 veryfast / medium）
  --encoder <auto|nvenc|qsv|amf|x264>
                                   视频编码器；默认 auto：优先显卡（NVENC/QSV/AMF），
                                   不可用时自动回退 CPU（x264）；导出始终为 MP4
  --tile <像素>                    覆盖超分分块大小（调试/显存不足时用）
  --max-frames <N>                 只处理前 N 个输入帧（冒烟测试）
  --out-scale <N>                  最终输出倍率（超采样）：4× 模型可设 2 或 1，
                                   先按模型 4× 出细节再缩到目标倍数；默认与模型倍率相同
  --dry-run                        只打印方案，不处理
  --json                           最终结果输出 JSON
  --json-progress                  进度按 JSON 行输出到 stderr

通用选项（多数命令可用）：
  --ffmpeg <路径>  --ffprobe <路径>  --runtime <onnxruntime.dll 路径>
  --models-dir <目录>  --worker <dxvideo-worker 路径>  --device <GPU 序号>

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
// 参数与路径解析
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

fn env_nonempty(key: &str) -> Option<String> {
    std::env::var(key).ok().filter(|v| !v.trim().is_empty())
}

fn resolve_ffmpeg(o: &SharedOpts, s: &Settings) -> PathBuf {
    PathBuf::from(
        o.ffmpeg
            .clone()
            .or_else(|| env_nonempty("DXVIDEO_FFMPEG"))
            .or_else(|| s.ffmpeg_path.clone())
            .unwrap_or_else(|| "ffmpeg".into()),
    )
}

fn resolve_ffprobe(o: &SharedOpts, s: &Settings) -> PathBuf {
    PathBuf::from(
        o.ffprobe
            .clone()
            .or_else(|| env_nonempty("DXVIDEO_FFPROBE"))
            .or_else(|| s.ffprobe_path.clone())
            .unwrap_or_else(|| "ffprobe".into()),
    )
}

fn resolve_models_dir(o: &SharedOpts, s: &Settings) -> PathBuf {
    PathBuf::from(
        o.models_dir
            .clone()
            .or_else(|| env_nonempty("DXVIDEO_MODELS_DIR"))
            .or_else(|| s.models_dir.clone())
            .unwrap_or_else(|| paths::models_dir().to_string_lossy().into_owned()),
    )
}

fn resolve_runtime(o: &SharedOpts, s: &Settings) -> PathBuf {
    PathBuf::from(
        o.runtime
            .clone()
            .or_else(|| env_nonempty("DXVIDEO_ORT_DLL"))
            .or_else(|| s.runtime_dll.clone())
            .unwrap_or_else(|| {
                paths::runtime_dir()
                    .join("onnxruntime.dll")
                    .to_string_lossy()
                    .into_owned()
            }),
    )
}

fn default_worker_path() -> PathBuf {
    let exe = if cfg!(windows) {
        "dxvideo-worker.exe"
    } else {
        "dxvideo-worker"
    };
    std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|d| d.join(exe)))
        .unwrap_or_else(|| PathBuf::from(exe))
}

fn resolve_worker(o: &SharedOpts) -> PathBuf {
    PathBuf::from(
        o.worker
            .clone()
            .or_else(|| env_nonempty("DXVIDEO_WORKER"))
            .unwrap_or_else(|| default_worker_path().to_string_lossy().into_owned()),
    )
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
    let mut json = false;
    let mut positional: Vec<String> = Vec::new();
    let mut i = 0;
    while i < args.len() {
        let a = args[i].as_str();
        if take_shared(a, args, &mut i, &mut o)? {
        } else if a == "--json" {
            json = true;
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
    let media = probe(&ctx.ffprobe, Path::new(&positional[0]))?;
    if json {
        println!("{}", serde_json::to_string_pretty(&media).unwrap());
    } else {
        print_media(&media);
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
// run
// ---------------------------------------------------------------------------

#[derive(Default)]
struct RunOpts {
    shared: SharedOpts,
    input: Option<String>,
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
    timeout: Option<u64>,
    max_restarts: Option<u32>,
    dry_run: bool,
    json: bool,
    json_progress: bool,
    // 以下三个仅用于自动化验收取消/暂停（不写进 --help）
    qa_cancel_after_ms: Option<u64>,
    qa_pause_after_ms: Option<u64>,
    qa_resume_after_ms: Option<u64>,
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
                    o.out_scale = Some(
                        val(args, &mut i, a)?
                            .parse()
                            .map_err(|_| Fail::Usage("--out-scale 需要正整数".into()))?,
                    )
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
                "--dry-run" => o.dry_run = true,
                "--json" => o.json = true,
                "--json-progress" => o.json_progress = true,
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
                _ if a.starts_with("--") => return Err(Fail::Usage(format!("run 不认识选项 {a}"))),
                _ => {
                    if o.input.is_some() {
                        return Err(Fail::Usage(format!("多余的参数：{a}")));
                    }
                    o.input = Some(args[i].clone());
                }
            }
        }
        i += 1;
    }
    if o.input.is_none() {
        return Err(Fail::Usage("run 需要指定一个视频文件".into()));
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

#[derive(Debug, Clone, Serialize)]
struct RunPlan {
    media: MediaInfo,
    recommendation: Recommendation,
    preset: Preset,
    preset_builtin: bool,
    output: PathBuf,
    output_width: usize,
    output_height: usize,
    output_fps: f64,
    input_frames_planned: u64,
    output_frames_est: u64,
    job: PipelineJob,
}

fn build_plan(
    o: &RunOpts,
    ctx: &Ctx,
    catalog: &Catalog,
    store: &PresetStore,
    settings: &Settings,
) -> Result<RunPlan, Fail> {
    let input = PathBuf::from(o.input.as_deref().unwrap_or_default());
    if !input.is_file() {
        return Err(Fail::Msg(format!("找不到视频文件：{}", input.display())));
    }
    let media = probe(&ctx.ffprobe, &input)?;
    let hint = parse_content(o.content.as_deref())?;
    let recommendation = recommend(&media, hint, catalog);

    if o.card.is_some() && o.preset.is_some() {
        return Err(Fail::Usage("--card 与 --preset 只能二选一".into()));
    }
    let (mut preset, preset_builtin) = if let Some(id) = &o.preset {
        store
            .find(id)
            .ok_or_else(|| Fail::Usage(format!("找不到预设「{id}」，用 presets list 查看")))?
    } else {
        let card = match &o.card {
            Some(c) => parse_card(c)?,
            None => recommendation.card,
        };
        (preset_for_card(card), true)
    };
    // 内置预设按内容提示选超分模型（实拍→实拍模型，动画/自动→动漫模型）；用户预设不改
    if preset_builtin && preset.uses_upscale() {
        if let Some(id) = suggest_upscale_model(catalog, hint) {
            preset.upscale_model = Some(id);
        }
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
    preset
        .check(catalog)
        .map_err(|e| Fail::Msg(format!("方案参数不合法：{e}")))?;

    let upscale = match &preset.upscale_model {
        Some(id) => {
            let spec = catalog.get(id).map_err(|e| Fail::Msg(e.to_string()))?;
            let scale = spec.upscale_scale().map_err(|e| Fail::Msg(e.to_string()))?;
            let downscale = match o.out_scale {
                Some(t) if t >= 1 && scale % t == 0 => scale / t,
                _ => 1,
            };
            let (path, variant_downscale) =
                ensure_upscale_variant(&ctx.models_dir, spec, downscale).map_err(|e| {
                    Fail::Msg(format!(
                        "模型「{}」不可用：{e}。\n提示：把权重放到 {}，或用 models import 导入",
                        spec.name,
                        ctx.models_dir.display()
                    ))
                })?;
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
                target_fps: None,
            })
        }
        None => None,
    };

    // 输出路径
    let output = match &o.out {
        Some(p) => {
            let p = PathBuf::from(p);
            if p.exists() {
                return Err(Fail::Msg(format!(
                    "输出文件已存在，不会覆盖：{}",
                    p.display()
                )));
            }
            p
        }
        None => {
            let out_dir = o
                .out_dir
                .as_ref()
                .map(PathBuf::from)
                .or_else(|| settings.output_dir.as_ref().map(PathBuf::from));
            resolve_output_path(&input, out_dir.as_deref(), &preset.output_suffix)?
        }
    };

    let job = PipelineJob {
        input: input.clone(),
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
        out_scale: o.out_scale,
    };
    job.validate().map_err(Fail::Usage)?;

    let model_scale = job.upscale.as_ref().map(|u| u.scale as usize).unwrap_or(1);
    let scale = job.out_scale.map(|s| s as usize).unwrap_or(model_scale);
    let mult = job.fps_multiplier() as u64;
    let planned_in = match o.max_frames {
        Some(n) => n,
        None => media.expected_input_frames().max(1),
    };
    Ok(RunPlan {
        media: media.clone(),
        recommendation,
        preset,
        preset_builtin,
        output,
        output_width: media.width as usize * scale,
        output_height: media.height as usize * scale,
        output_fps: media.fps * mult as f64,
        input_frames_planned: planned_in,
        output_frames_est: planned_in.saturating_mul(mult),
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
    println!(
        "推荐  {}（置信度 {:.0}%）{}",
        p.recommendation.card.title_zh(),
        p.recommendation.confidence * 100.0,
        if p.preset_builtin {
            ""
        } else {
            "；使用自定义预设"
        }
    );
    for r in &p.recommendation.reasons {
        println!("      · {r}");
    }
    println!("方案  {}（预设 {}）", p.preset.name, p.preset.id);
    if let Some(u) = &p.job.upscale {
        let name = catalog.get(&u.id).map(|s| s.name.as_str()).unwrap_or(&u.id);
        println!("      高清放大｜{name} ×{} · 分块 {}", u.scale, u.tile);
    }
    if let Some(i) = &p.job.interp {
        let name = catalog.get(&i.id).map(|s| s.name.as_str()).unwrap_or(&i.id);
        println!(
            "      补帧｜{name} · 帧率 ×{} → {:.2} 帧/秒",
            i.fps_multiplier, p.output_fps
        );
    }
    println!("输出  {}", p.output.display());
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
}

struct ProgressPrinter {
    json: bool,
    tty: bool,
    last_pct: i32,
    last_stage: Option<Stage>,
    line_open: bool,
}

impl ProgressPrinter {
    fn new(json: bool) -> Self {
        Self {
            json,
            tty: std::io::stderr().is_terminal(),
            last_pct: -1,
            last_stage: None,
            line_open: false,
        }
    }

    fn on_progress(&mut self, p: &Progress) {
        if self.json {
            let _ = writeln!(std::io::stderr(), "{}", serde_json::to_string(p).unwrap());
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
            "  收尾中 · 正在写入文件…".to_string()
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

fn cmd_run(args: &[String], settings: &Settings) -> Result<(), Fail> {
    let o = parse_run_opts(args)?;
    let catalog = Catalog::builtin().map_err(|e| Fail::Msg(e.to_string()))?;
    let store = PresetStore::load(&paths::presets_path()).map_err(|e| Fail::Msg(e.to_string()))?;
    let ctx = build_ctx(&o.shared, settings);
    let plan = build_plan(&o, &ctx, &catalog, &store, settings)?;

    if o.dry_run {
        if o.json {
            println!("{}", serde_json::to_string_pretty(&plan).unwrap());
        } else {
            print_plan(&plan, &catalog);
            println!("（演练模式：未开始处理）");
        }
        return Ok(());
    }

    if !o.json {
        print_plan(&plan, &catalog);
    }

    // 预检：运行库与 worker 必须存在，否则给出可操作的提示而不是等到管线里报错
    if !ctx.runtime.is_file() {
        return Err(Fail::Msg(format!(
            "找不到 ONNX 运行库：{}\n把 onnxruntime.dll 与 DirectML.dll 放到 {}，或用 --runtime 指定。",
            ctx.runtime.display(),
            paths::runtime_dir().display()
        )));
    }
    if !ctx.worker.is_file() {
        return Err(Fail::Msg(format!(
            "找不到推理进程程序：{}\n先执行 cargo build --workspace --release，或用 --worker 指定路径。",
            ctx.worker.display()
        )));
    }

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
    let paths = RunPaths {
        ffmpeg: ctx.ffmpeg,
        ffprobe: ctx.ffprobe,
        worker_exe: ctx.worker,
        runtime_dll: ctx.runtime,
        device_id: ctx.device_id,
        request_timeout_secs: o.timeout.unwrap_or(180),
        max_worker_restarts: o.max_restarts.unwrap_or(2),
    };
    let t0 = std::time::Instant::now();
    let mut printer = ProgressPrinter::new(o.json_progress);
    let result = run_pipeline(&plan.job, &paths, &control, &mut |p| printer.on_progress(p));
    printer.finish();

    match result {
        Ok(summary) => {
            if o.json {
                let report = serde_json::json!({
                    "ok": true,
                    "card": plan.recommendation.card,
                    "preset_id": plan.preset.id,
                    "preset_name": plan.preset.name,
                    "recommendation": plan.recommendation,
                    "summary": summary,
                });
                println!("{}", serde_json::to_string_pretty(&report).unwrap());
            } else {
                print_summary(&summary, &plan);
            }
            let _ = t0;
            Ok(())
        }
        Err(e) => Err(Fail::Engine(e)),
    }
}

fn print_summary(s: &RunSummary, plan: &RunPlan) {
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
    if plan.preset.id != "manual" && s.output_path.is_empty() {
        // 不会发生；保留字段使用避免未用告警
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
    let json = args.iter().any(|a| a == "--json");
    let path = paths::presets_path();
    let store = PresetStore::load(&path).map_err(|e| Fail::Msg(e.to_string()))?;
    let builtins = builtin_presets();
    if json {
        let v = serde_json::json!({
            "user_presets_path": path.to_string_lossy(),
            "builtin": builtins,
            "user": store.presets,
        });
        println!("{}", serde_json::to_string_pretty(&v).unwrap());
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
    let mut json = false;
    let mut positional: Vec<String> = Vec::new();
    let mut i = 0;
    let rest = if args.is_empty() { args } else { &args[1..] };
    while i < rest.len() {
        let a = rest[i].as_str();
        if take_shared(a, rest, &mut i, &mut shared)? {
        } else if a == "--json" {
            json = true;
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
                items.push(serde_json::json!({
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
            if json {
                let v = serde_json::json!({
                    "models_dir": models_dir.to_string_lossy(),
                    "installed": ready_ok,
                    "verified": ready_total,
                    "models": items,
                });
                println!("{}", serde_json::to_string_pretty(&v).unwrap());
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
                println!("已验证模型已安装 {ready_ok}/{ready_total} 个；其余 {} 个模型尚未导出 ONNX（待验证）。", catalog.models.len().saturating_sub(ready_total));
                if ready_ok < ready_total {
                    println!("提示：用 models import <模型id> <本地onnx文件> 安装已验证的模型。");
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
            println!("已安装  {} → {}", spec.id, dest.display());
            println!(
                "校验    sha256 通过（{}）",
                spec.sha256.as_deref().unwrap_or("")
            );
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
            println!("已下载并校验  {} → {}", spec.id, dest.display());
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
    let mut i = 0;
    while i < args.len() {
        let a = args[i].as_str();
        if take_shared(a, args, &mut i, &mut o)? {
        } else if a.starts_with("--") {
            return Err(Fail::Usage(format!("doctor 不认识选项 {a}")));
        } else {
            return Err(Fail::Usage(format!("doctor 不接受位置参数：{a}")));
        }
        i += 1;
    }
    let ctx = build_ctx(&o, settings);
    println!("DxVideo 运行环境检查");
    println!("  数据目录  {}", paths::data_dir().display());
    let ff = tool_version(&ctx.ffmpeg, &["-version"]);
    println!("  ffmpeg    {}", status_line(&ff, &ctx.ffmpeg));
    let fp = tool_version(&ctx.ffprobe, &["-version"]);
    println!("  ffprobe   {}", status_line(&fp, &ctx.ffprobe));
    if ctx.runtime.is_file() {
        println!("  运行库    可用  {}", ctx.runtime.display());
    } else {
        println!(
            "  运行库    缺失  {}（把 onnxruntime.dll 和 DirectML.dll 放到 {}，或用 --runtime 指定）",
            ctx.runtime.display(),
            paths::runtime_dir().display()
        );
    }
    if ctx.worker.is_file() {
        println!("  推理进程  可用  {}", ctx.worker.display());
    } else {
        println!(
            "  推理进程  缺失  {}（执行 cargo build --workspace --release，或用 --worker 指定）",
            ctx.worker.display()
        );
    }
    println!("  设备序号  {}（DirectML：0 通常是独显）", ctx.device_id);
    if ff.is_ok() {
        let enc = resolve_video_encoder(&ctx.ffmpeg, "auto");
        println!("  视频编码  {}（默认 auto）", encoder_display_zh(&enc));
    }
    let catalog = Catalog::builtin().map_err(|e| Fail::Msg(e.to_string()))?;
    println!("  模型目录  {}", ctx.models_dir.display());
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
    let body = ff.is_ok() && fp.is_ok() && ctx.runtime.is_file() && ctx.worker.is_file();
    if !body {
        println!("\n结论：核心组件还不齐，按上面的提示补齐后即可处理视频。");
    } else {
        println!("\n结论：核心组件已就绪，可以运行 run 命令。");
    }
    Ok(())
}

fn tool_version(tool: &Path, args: &[&str]) -> Result<String, String> {
    let out = Command::new(tool)
        .args(args)
        .stdin(std::process::Stdio::null())
        .output()
        .map_err(|e| format!("启动失败：{e}"))?;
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
