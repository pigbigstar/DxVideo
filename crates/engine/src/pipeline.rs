use std::ffi::OsString;
use std::fs;
use std::io::{self, BufReader, BufWriter, Read, Write};
use std::path::PathBuf;
use std::process::{Child, ChildStderr, ChildStdin, ChildStdout, Command, ExitStatus, Stdio};
use std::sync::{mpsc, Arc, Mutex};
use std::time::{Duration, Instant};

use dxvideo_core::{AudioMode, MediaInfo};
use dxvideo_inference::scene_mad;
use dxvideo_worker::{
    InitRequest, InterpInit, UpscaleInit, WorkerClient, WorkerConfig, WorkerError,
};
use serde::{Deserialize, Serialize};

use crate::control::Control;
use crate::downscale::downscale_rgb_to;
use crate::encoder::{amf_quality, nvenc_preset, qsv_preset, resolve_video_encoder};
use crate::error::{EngineError, EngineResult};
use crate::job::{PipelineJob, RunPaths, VerifyMode};
use crate::probe::probe_detail;
use crate::progress::{Progress, Stage};
use crate::verify::{expected_audio_secs, verify_output, VerificationReport, VerifyExpect};

const PROGRESS_INTERVAL: Duration = Duration::from_millis(200);

/// 输出画面最长边上限：RTX 30 系 H.264 NVENC 最大 4096（HEVC 才是 8192），
/// 超出时硬件编码器直接报 “No capable devices found”，所以在开跑前拦住并给出中文提示。
pub const MAX_OUTPUT_EDGE: usize = 4096;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RunSummary {
    pub input_path: String,
    pub output_path: String,
    pub input_frames: u64,
    pub output_frames: u64,
    pub output_width: usize,
    pub output_height: usize,
    pub output_fps: f64,
    pub scene_cuts: u64,
    pub worker_restarts: u32,
    pub elapsed_secs: f64,
    /// 实际使用的视频编码器（auto 解析后的结果，例如 h264_nvenc / libx264）。
    #[serde(default)]
    pub video_encoder: String,
    pub input_media: MediaInfo,
    /// 输出自动校验结果（分辨率 / 帧率 / 时长 / 音频同步 / 全量解码）。
    #[serde(default)]
    pub verification: Option<VerificationReport>,
}

/// 跑完整管线：ffprobe → ffmpeg 解码 → [RIFE + 切镜守卫] → [分块超分] → ffmpeg 编码（音频直通/转 AAC）。
///
/// - 任何失败/取消都会杀掉子进程并删除半成品输出。
/// - 推理在独立 worker 进程；worker 崩溃或超时会重启并重试当前帧（有次数上限）。
/// - `progress` 在准备、每 ≥200ms、收尾、完成时被调用。
pub fn run_pipeline(
    job: &PipelineJob,
    paths: &RunPaths,
    control: &Control,
    progress: &mut dyn FnMut(&Progress),
) -> EngineResult<RunSummary> {
    job.validate().map_err(EngineError::Unsupported)?;
    if !job.input.is_file() {
        return Err(EngineError::InputNotFound(job.input.display().to_string()));
    }
    if let Some(u) = &job.upscale {
        if !u.path.is_file() {
            return Err(EngineError::Pipeline(format!(
                "超分模型文件不存在：{}",
                u.path.display()
            )));
        }
    }
    if let Some(i) = &job.interp {
        if !i.path.is_file() {
            return Err(EngineError::Pipeline(format!(
                "补帧模型文件不存在：{}",
                i.path.display()
            )));
        }
    }
    if job.output.exists() {
        return Err(EngineError::Output(format!(
            "输出文件已存在：{}",
            job.output.display()
        )));
    }
    let (needs_upscale, needs_interp) = (job.upscale.is_some(), job.interp.is_some());
    let detail = probe_detail(&paths.ffprobe, &job.input)?;
    let media = detail.media.clone();
    let w = media.width as usize;
    let h = media.height as usize;
    let model_scale = job.upscale.as_ref().map(|u| u.scale as usize).unwrap_or(1);
    let out_scale = job.out_scale.map(|o| o as usize).unwrap_or(model_scale);
    // 模型文件可能自带降采样尾部（变体）：worker 实际输出倍率 = 模型倍率 / 变体缩小倍率
    let variant_downscale = job
        .upscale
        .as_ref()
        .map(|u| u.variant_downscale.max(1) as usize)
        .unwrap_or(1);
    let engine_scale = (model_scale / variant_downscale).max(1);
    // 目标尺寸：指定 out_size 时直出该尺寸（任意比例超采样，Lanczos3 收尾）；否则按 out_scale 整数倍。
    let (ow, oh) = match job.out_size {
        Some(s) => {
            let (tw, th) = (s.width as usize, s.height as usize);
            let (max_w, max_h) = (w * engine_scale, h * engine_scale);
            if tw > max_w || th > max_h {
                return Err(EngineError::Unsupported(format!(
                    "输出尺寸 {tw}×{th} 超过当前模型的超分能力（最大 {max_w}×{max_h}）；请改用更大倍率的模型"
                )));
            }
            (tw, th)
        }
        None => (w * out_scale, h * out_scale),
    };
    // yuv420p 编码要求偶数尺寸：奇数时编码器补 1 像素，校验与摘要按补齐后的实际尺寸
    let (enc_w, enc_h) = (ow + ow % 2, oh + oh % 2);
    if enc_w > MAX_OUTPUT_EDGE || enc_h > MAX_OUTPUT_EDGE {
        return Err(EngineError::Unsupported(format!(
            "输出尺寸 {enc_w}×{enc_h} 超过硬件编码上限（最长边 {} 像素）；请改用更小的输出尺寸或倍率",
            MAX_OUTPUT_EDGE
        )));
    }
    // 输出帧率：指定目标帧率时补到该帧率（源已 ≥ 目标则保持原帧率直通）；
    // 否则按旧行为 ×fps_multiplier（2×）。
    let src_fps = if media.fps > 0.0 { media.fps } else { 30.0 };
    let mult = job.fps_multiplier() as u64;
    let out_fps = match job.interp.as_ref().and_then(|i| i.target_fps) {
        Some(t) if t > src_fps * 1.001 => t,
        Some(_) => src_fps,
        None => src_fps * mult as f64,
    };
    let fps_ratio = (out_fps / src_fps).max(1.0);

    let planned_in = match job.max_frames {
        Some(n) => n,
        None => match job.trim_duration {
            Some(d) => ((d * media.fps).round() as u64).max(1),
            None => media.expected_input_frames().max(1),
        },
    };
    let total_out_est = ((planned_in as f64) * fps_ratio).round().max(1.0) as u64;
    let work_stage = match (needs_upscale, needs_interp) {
        (true, true) => Stage::UpscalingAndInterpolating,
        (true, false) => Stage::Upscaling,
        (false, true) => Stage::Interpolating,
        (false, false) => Stage::Preparing,
    };

    if let Some(parent) = job.output.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent).map_err(|e| {
                EngineError::Output(format!("无法创建输出目录 {}：{e}", parent.display()))
            })?;
        }
    }

    let t_start = Instant::now();
    let mut scene_cuts = 0u64;
    let mut worker_restarts = 0u32;

    // 准备阶段进度
    let prep = build_progress(
        Stage::Preparing,
        0.0,
        0,
        planned_in,
        0,
        total_out_est,
        t_start.elapsed().as_secs_f64(),
        0,
        0,
    );
    progress(&prep);
    control.checkpoint()?;

    // 启动推理 worker（独立进程）。模型加载 + DirectML 会话初始化约 0.6–0.8 秒，
    // 放到后台线程里与解码/编码进程启动、编码器探测重叠，缩短开跑前等待。
    let mut worker: Option<WorkerClient> = None;
    let worker_init = if needs_upscale || needs_interp {
        let init = InitRequest {
            runtime_dll: paths.runtime_dll.to_string_lossy().into_owned(),
            device_id: paths.device_id,
            upscale: job.upscale.as_ref().map(|u| UpscaleInit {
                model_path: u.path.to_string_lossy().into_owned(),
                scale: engine_scale as u32,
                tile: u.tile,
                tile_pad: u.tile_pad,
            }),
            interp: job.interp.as_ref().map(|i| InterpInit {
                model_path: i.path.to_string_lossy().into_owned(),
                pad_multiple: i.pad_multiple,
            }),
        };
        let mut cfg = WorkerConfig::new(paths.worker_exe.clone(), init);
        cfg.request_timeout = Duration::from_secs(paths.request_timeout_secs.max(5));
        cfg.max_restarts = paths.max_worker_restarts;
        Some(std::thread::spawn(move || {
            let mut c = WorkerClient::new(cfg);
            c.start().map(|()| c)
        }))
    } else {
        None
    };

    // 半成品输出守卫：失败/取消自动删除
    let mut out_guard = OutputGuard {
        path: job.output.clone(),
        armed: true,
    };

    // 解码进程：rawvideo rgb24 到 stdout
    let mut dcmd = Command::new(&paths.ffmpeg);
    dcmd.args(["-hide_banner", "-loglevel", "error", "-nostdin"]);
    if let Some(s) = job.trim_start.filter(|s| *s > 0.0) {
        dcmd.arg("-ss").arg(format!("{s:.3}"));
    }
    if let Some(d) = job.trim_duration {
        dcmd.arg("-t").arg(format!("{d:.3}"));
    }
    dcmd.arg("-i")
        .arg(&job.input)
        .args([
            "-map",
            "0:v:0",
            "-an",
            "-sn",
            "-dn",
            "-fps_mode",
            "passthrough",
            "-f",
            "rawvideo",
            "-pix_fmt",
            "rgb24",
            "pipe:1",
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    no_window(&mut dcmd);
    let mut dec = dcmd.spawn().map_err(|e| {
        EngineError::Ffmpeg(format!(
            "无法启动 ffmpeg 解码（{}）：{e}",
            paths.ffmpeg.display()
        ))
    })?;
    let dec_stdout = dec.stdout.take().expect("piped stdout");
    let dec_err = drain_stderr(dec.stderr.take());
    let mut dec_guard = ChildGuard(Some(dec));
    let dec_out = BufReader::with_capacity(1 << 20, dec_stdout);

    // 编码进程：stdin rawvideo → H.264 / MP4（+ 原文件音轨）；默认优先显卡编码
    let audio_plan = audio_plan(job.audio_mode, &media);
    let video_encoder = resolve_video_encoder(&paths.ffmpeg, &job.video_encoder);
    let enc_args = encoder_args(job, &media, ow, oh, out_fps, audio_plan, &video_encoder);
    let mut ecmd = Command::new(&paths.ffmpeg);
    ecmd.args(&enc_args)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::piped());
    no_window(&mut ecmd);
    let mut enc = ecmd.spawn().map_err(|e| {
        EngineError::Ffmpeg(format!(
            "无法启动 ffmpeg 编码（{}）：{e}",
            paths.ffmpeg.display()
        ))
    })?;
    let enc_stdin = enc.stdin.take().expect("piped stdin");
    let enc_err = drain_stderr(enc.stderr.take());
    let mut enc_guard = ChildGuard(Some(enc));

    // 等后台 worker 初始化完成（失败时 dec_guard / enc_guard 析构会自动结束子进程）
    if let Some(handle) = worker_init {
        let started = handle
            .join()
            .map_err(|_| EngineError::Pipeline("推理进程启动线程异常".into()))?;
        match started {
            Ok(c) => {
                worker_restarts = c.restarts_used();
                worker = Some(c);
            }
            Err(e) => return Err(map_worker_error(e)),
        }
    }

    let dec_tail = Arc::clone(&dec_err);
    let frame_bytes = w * h * 3;
    let limit = job.max_frames.unwrap_or(u64::MAX);
    let mut last_emit = Instant::now();
    let mut hit_limit = false;
    let mut n_in: u64 = 0;
    let mut n_out: u64 = 0;

    // 闭包外先把需要反复用的进度构建逻辑写成小闭包
    let emit_progress = |progress: &mut dyn FnMut(&Progress),
                         stage: Stage,
                         frac_override: Option<f32>,
                         in_done: u64,
                         out_done: u64,
                         restarts: u32,
                         cuts: u64| {
        let elapsed = t_start.elapsed().as_secs_f64();
        let frac = frac_override.unwrap_or_else(|| {
            if total_out_est == 0 {
                0.0
            } else {
                ((out_done as f64) / (total_out_est as f64)).min(0.985) as f32
            }
        });
        let p = build_progress(
            stage,
            frac,
            in_done,
            planned_in,
            out_done,
            total_out_est,
            elapsed,
            restarts,
            cuts,
        );
        progress(&p);
    };

    // 核心处理；用闭包包住以便统一收尾/清理（解码/编码各一条线程与推理重叠）
    let work_result: EngineResult<()> =
        (|dec_out: BufReader<ChildStdout>, enc_stdin: ChildStdin| -> EngineResult<()> {
            // —— 解码读线程：读帧进可复用缓冲，经有界通道送给主循环 ——
            let pool: Arc<Mutex<Vec<Vec<u8>>>> = Arc::new(Mutex::new(Vec::new()));
            let (dec_tx, dec_rx) = mpsc::sync_channel::<DecMsg>(3);
            {
                let pool = Arc::clone(&pool);
                let dec_tail_reader = Arc::clone(&dec_tail);
                std::thread::spawn(move || {
                    let mut reader = dec_out;
                    let mut frame_no: u64 = 0;
                    loop {
                        let mut buf = pool
                            .lock()
                            .ok()
                            .and_then(|mut p| p.pop())
                            .unwrap_or_else(|| vec![0u8; frame_bytes]);
                        let msg = match read_frame(&mut reader, &mut buf) {
                            Ok(FrameRead::Frame) => {
                                frame_no += 1;
                                DecMsg::Frame(buf)
                            }
                            Ok(FrameRead::Eof) => DecMsg::Eof,
                            Ok(FrameRead::Truncated) => DecMsg::Truncated(frame_no + 1),
                            Err(e) => DecMsg::Error(format!(
                                "读取解码输出失败：{e}；{}",
                                tail_text(&dec_tail_reader)
                            )),
                        };
                        let stop = !matches!(msg, DecMsg::Frame(_));
                        if dec_tx.send(msg).is_err() {
                            break;
                        }
                        if stop {
                            break;
                        }
                    }
                });
            }

            // —— 编码写线程：独立阻塞写编码器 stdin，让编码与推理重叠 ——
            let out_frame_bytes = ow * oh * 3;
            let enc_cap = (64usize * 1024 * 1024 / out_frame_bytes.max(1)).clamp(1, 4);
            let (enc_tx, enc_rx) = mpsc::sync_channel::<Arc<Vec<u8>>>(enc_cap);
            let writer_err: Arc<Mutex<Option<String>>> = Arc::new(Mutex::new(None));
            let writer_err_w = Arc::clone(&writer_err);
            let writer_handle = std::thread::spawn(move || -> EngineResult<()> {
                let mut out = BufWriter::with_capacity(1 << 20, enc_stdin);
                for frame in enc_rx {
                    if let Err(e) = out.write_all(&frame) {
                        let msg = format!("写入编码器失败：{e}");
                        if let Ok(mut g) = writer_err_w.lock() {
                            *g = Some(msg.clone());
                        }
                        return Err(EngineError::Ffmpeg(msg));
                    }
                }
                if let Err(e) = out.flush() {
                    let msg = format!("刷新编码器失败：{e}");
                    if let Ok(mut g) = writer_err_w.lock() {
                        *g = Some(msg.clone());
                    }
                    return Err(EngineError::Ffmpeg(msg));
                }
                Ok(())
            });

            let mut sink = Sink {
                worker: worker.as_mut(),
                enc_tx,
                writer_err,
                enc_tail: Arc::clone(&enc_err),
                do_upscale: needs_upscale,
                target: (ow, oh),
                last_out: Arc::new(Vec::new()),
                has_last: false,
                n_out: 0,
            };

            if needs_interp {
                // —— 需要补帧：把每个源帧映射到输出时间网格（k_i = round(i × 输出/源帧率)），
                //    源帧之间按时间比例插帧（timestep = j / gap，24→60 这类非整数倍也成立）；
                //    源帧率已 ≥ 目标帧率时 gap 恒为 1，等于逐帧直通。 ——
                let ratio = fps_ratio;
                let grid = |i: u64| -> u64 { ((i as f64) * ratio).round() as u64 };
                let mut fa = match recv_decoded(&dec_rx, &dec_tail)? {
                    Some(f) => f,
                    None => {
                        return Err(EngineError::Ffmpeg(format!(
                            "视频里没有可解码的画面；{}",
                            tail_text(&dec_tail)
                        )))
                    }
                };
                n_in = 1;
                let mut k_prev: u64 = 0; // 当前源帧 a 的输出网格位置
                loop {
                    if n_in >= limit {
                        hit_limit = true;
                        break;
                    }
                    control.checkpoint()?;
                    let Some(fb) = recv_decoded(&dec_rx, &dec_tail)? else {
                        break;
                    };
                    // 输出当前帧 a
                    sink.emit(&fa, w, h)?;
                    // a 与 b 之间的插值帧（网格 k_prev+1 .. k_b-1）
                    let k_b = grid(n_in);
                    let gap = k_b.saturating_sub(k_prev);
                    if gap > 1 {
                        let mad = scene_mad(&fa, &fb, w, h);
                        if mad >= job.scene_cut_threshold {
                            // 切镜：不跨镜头插值，复制 a（复用已超分的结果）
                            scene_cuts += 1;
                            for _ in 1..gap {
                                sink.emit_repeat()?;
                            }
                        } else {
                            for j in 1..gap {
                                let t = j as f32 / gap as f32;
                                let mid = {
                                    let wc = sink.worker.as_mut().expect("interp 需要 worker");
                                    wc.interp(&fa, &fb, w, h, t).map_err(map_worker_error)?
                                };
                                sink.emit(&mid, w, h)?;
                            }
                        }
                    }
                    n_out = sink.n_out;
                    n_in += 1;
                    let old = std::mem::replace(&mut fa, fb);
                    return_buf(&pool, old);
                    k_prev = k_b;
                    if n_out <= 2 || last_emit.elapsed() >= PROGRESS_INTERVAL {
                        emit_progress(
                            progress,
                            work_stage,
                            None,
                            n_in.saturating_sub(1),
                            n_out,
                            worker_restarts,
                            scene_cuts,
                        );
                        last_emit = Instant::now();
                    }
                }
                // 最后一帧：输出到它的网格位置，再重复补齐到总帧数，时长与音轨对齐
                control.checkpoint()?;
                sink.emit(&fa, w, h)?;
                let out_total = ((n_in as f64) * ratio).round().max(1.0) as u64;
                while sink.n_out < out_total {
                    sink.emit_repeat()?;
                }
                n_out = sink.n_out;
                emit_progress(
                    progress,
                    work_stage,
                    None,
                    n_in,
                    n_out,
                    worker_restarts,
                    scene_cuts,
                );
            } else {
                // —— 不补帧：逐帧处理 ——
                loop {
                    if n_in >= limit {
                        hit_limit = true;
                        break;
                    }
                    control.checkpoint()?;
                    let Some(buf) = recv_decoded(&dec_rx, &dec_tail)? else {
                        break;
                    };
                    n_in += 1;
                    sink.emit(&buf, w, h)?;
                    n_out = sink.n_out;
                    return_buf(&pool, buf);
                    if n_out <= 2 || last_emit.elapsed() >= PROGRESS_INTERVAL {
                        emit_progress(
                            progress,
                            work_stage,
                            None,
                            n_in,
                            n_out,
                            worker_restarts,
                            scene_cuts,
                        );
                        last_emit = Instant::now();
                    }
                }
            }
            if n_in == 0 {
                return Err(EngineError::Ffmpeg(format!(
                    "视频里没有可解码的画面；{}",
                    tail_text(&dec_tail)
                )));
            }
            n_out = sink.n_out;
            // 关闭编码器 stdin：先 drop Sink（关闭队列发送端），等写线程 flush 完并关 stdin
            drop(sink);
            drop(dec_rx);
            writer_handle
                .join()
                .map_err(|_| EngineError::Pipeline("编码写入线程异常退出".into()))??;
            Ok(())
        })(dec_out, enc_stdin);

    // 收尾：无论成功失败都要处理子进程（顺序有讲究：失败时先杀进程再删文件）
    if let Err(e) = work_result {
        dec_guard.kill();
        enc_guard.kill();
        return Err(e);
    }

    // 检查解码器是否正常结束（达到 max_frames 时主动终止是合法的）
    if hit_limit {
        dec_guard.kill();
    } else {
        let mut dg = dec_guard;
        match dg.wait_status() {
            Ok(st) if st.success() => {}
            Ok(st) => {
                enc_guard.kill();
                return Err(EngineError::Ffmpeg(format!(
                    "视频解码失败（退出码 {}）：{}",
                    st.code().unwrap_or(-1),
                    tail_text(&dec_tail)
                )));
            }
            Err(e) => {
                enc_guard.kill();
                return Err(EngineError::Ffmpeg(format!("等待解码进程失败：{e}")));
            }
        }
    }

    // 等待编码器完成
    let enc_status = enc_guard.wait_status();
    match enc_status {
        Ok(st) if st.success() => {}
        Ok(st) => {
            return Err(EngineError::Ffmpeg(format!(
                "视频编码失败（退出码 {}）：{}",
                st.code().unwrap_or(-1),
                tail_text(&enc_err)
            )));
        }
        Err(e) => return Err(EngineError::Ffmpeg(format!("等待编码进程失败：{e}"))),
    }
    if !job.output.is_file() {
        return Err(EngineError::Output("编码器没有生成输出文件".into()));
    }
    // 输出自动校验：失败时 OutputGuard 仍处于 armed，会删除半成品；原始素材（输入文件）不被改动
    let verification = if job.verify == VerifyMode::Off {
        None
    } else {
        let expect_audio = if audio_plan.is_some() {
            expected_audio_secs(&detail, job.trim_start, job.trim_duration)
        } else {
            None
        };
        let expect = VerifyExpect {
            width: enc_w,
            height: enc_h,
            fps: out_fps,
            output_frames: n_out,
            video_duration_secs: n_out as f64 / out_fps.max(1e-6),
            audio_duration_secs: expect_audio,
            max_frames: job.max_frames.is_some(),
        };
        Some(verify_output(
            &paths.ffmpeg,
            &paths.ffprobe,
            &job.output,
            &expect,
            job.verify,
        )?)
    };
    out_guard.armed = false;
    worker_restarts = worker.as_ref().map(|c| c.restarts_used()).unwrap_or(0);

    let elapsed = t_start.elapsed().as_secs_f64();
    emit_progress(
        progress,
        Stage::Finalizing,
        Some(0.985),
        n_in,
        n_out,
        worker_restarts,
        scene_cuts,
    );
    emit_progress(
        progress,
        Stage::Done,
        Some(1.0),
        n_in,
        n_out,
        worker_restarts,
        scene_cuts,
    );

    // 先停 worker（drop 时自动 shutdown）
    drop(worker);

    Ok(RunSummary {
        input_path: job.input.display().to_string(),
        output_path: job.output.display().to_string(),
        input_frames: n_in,
        output_frames: n_out,
        output_width: enc_w,
        output_height: enc_h,
        output_fps: out_fps,
        scene_cuts,
        worker_restarts,
        elapsed_secs: elapsed,
        video_encoder,
        input_media: media,
        verification,
    })
}

#[allow(clippy::too_many_arguments)]
fn build_progress(
    stage: Stage,
    fraction: f32,
    in_done: u64,
    in_total: u64,
    out_done: u64,
    out_total: u64,
    elapsed: f64,
    restarts: u32,
    cuts: u64,
) -> Progress {
    let eta_secs = if stage == Stage::Done {
        Some(0.0)
    } else if out_done > 0 && elapsed > 0.05 {
        let remaining = out_total.saturating_sub(out_done) as f64;
        Some((elapsed / out_done as f64) * remaining)
    } else {
        None
    };
    Progress {
        stage,
        fraction: fraction.clamp(0.0, 1.0),
        input_frames_done: in_done,
        input_frames_total: in_total,
        output_frames_done: out_done,
        output_frames_total_est: out_total,
        elapsed_secs: elapsed,
        eta_secs,
        output_fps: if elapsed > 0.0 {
            out_done as f64 / elapsed
        } else {
            0.0
        },
        message: stage.label_zh().to_string(),
        worker_restarts: restarts,
        scene_cuts: cuts,
    }
}

// ---------------------------------------------------------------------------
// 输出守卫 / 子进程守卫
// ---------------------------------------------------------------------------

struct OutputGuard {
    path: PathBuf,
    armed: bool,
}

impl Drop for OutputGuard {
    fn drop(&mut self) {
        if self.armed {
            let _ = fs::remove_file(&self.path);
        }
    }
}

struct ChildGuard(Option<Child>);

impl ChildGuard {
    fn kill(&mut self) {
        if let Some(mut c) = self.0.take() {
            let _ = c.kill();
            let _ = c.wait();
        }
    }

    fn wait_status(&mut self) -> io::Result<ExitStatus> {
        let mut c = self
            .0
            .take()
            .ok_or_else(|| io::Error::other("进程已被回收"))?;
        c.wait()
    }
}

impl Drop for ChildGuard {
    fn drop(&mut self) {
        self.kill();
    }
}

// ---------------------------------------------------------------------------
// 解码帧通道
// ---------------------------------------------------------------------------

enum DecMsg {
    Frame(Vec<u8>),
    Eof,
    /// 解码出的第 N 帧不完整（截断）
    Truncated(u64),
    Error(String),
}

/// 从解码线程取下一帧；Eof 返回 Ok(None)。缓冲用完后通过 `return_buf` 归还池子复用。
fn recv_decoded(
    dec_rx: &mpsc::Receiver<DecMsg>,
    dec_tail: &Arc<Mutex<String>>,
) -> EngineResult<Option<Vec<u8>>> {
    match dec_rx.recv() {
        Ok(DecMsg::Frame(buf)) => Ok(Some(buf)),
        Ok(DecMsg::Eof) => Ok(None),
        Ok(DecMsg::Truncated(n)) => Err(EngineError::Ffmpeg(format!(
            "解码出的帧不完整（第 {n} 帧）；{}",
            tail_text(dec_tail)
        ))),
        Ok(DecMsg::Error(e)) => Err(EngineError::Ffmpeg(e)),
        Err(_) => Err(EngineError::Ffmpeg(format!(
            "读取解码输出失败：解码线程已退出；{}",
            tail_text(dec_tail)
        ))),
    }
}

fn return_buf(pool: &Mutex<Vec<Vec<u8>>>, buf: Vec<u8>) {
    if let Ok(mut p) = pool.lock() {
        if p.len() < 8 {
            p.push(buf);
        }
    }
}

// ---------------------------------------------------------------------------
// 帧读取
// ---------------------------------------------------------------------------

enum FrameRead {
    Frame,
    Eof,
    Truncated,
}

fn read_frame<R: Read>(r: &mut R, buf: &mut [u8]) -> io::Result<FrameRead> {
    let mut filled = 0usize;
    while filled < buf.len() {
        match r.read(&mut buf[filled..]) {
            Ok(0) => {
                return Ok(if filled == 0 {
                    FrameRead::Eof
                } else {
                    FrameRead::Truncated
                })
            }
            Ok(n) => filled += n,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(e),
        }
    }
    Ok(FrameRead::Frame)
}

fn drain_stderr(stderr: Option<ChildStderr>) -> Arc<Mutex<String>> {
    let buf = Arc::new(Mutex::new(String::new()));
    let Some(mut s) = stderr else {
        return buf;
    };
    let b2 = Arc::clone(&buf);
    std::thread::spawn(move || {
        let mut chunk = [0u8; 4096];
        loop {
            match s.read(&mut chunk) {
                Ok(0) => break,
                Ok(n) => {
                    if let Ok(mut g) = b2.lock() {
                        if g.len() < 64 * 1024 {
                            g.push_str(&String::from_utf8_lossy(&chunk[..n]));
                        }
                    }
                }
                Err(_) => break,
            }
        }
    });
    buf
}

fn tail_text(t: &Arc<Mutex<String>>) -> String {
    let g = t.lock().unwrap();
    let s = g.trim();
    if s.is_empty() {
        "无更多信息".into()
    } else {
        let lines: Vec<&str> = s.lines().collect();
        lines[lines.len().saturating_sub(3)..].join(" | ")
    }
}

fn no_window(cmd: &mut Command) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    #[cfg(not(windows))]
    let _ = cmd;
}

fn map_worker_error(e: WorkerError) -> EngineError {
    if e.is_oom() {
        return EngineError::Inference(format!("显存不足：{e}"));
    }
    EngineError::Inference(e.to_string())
}

// ---------------------------------------------------------------------------
// ffmpeg 参数
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum AudioPlan {
    /// 直接复制音轨。
    Copy,
    /// 重新编码为 AAC（源音频编码不适合放进 MP4，或用户要求）。
    Aac,
}

fn audio_plan(mode: AudioMode, media: &MediaInfo) -> Option<AudioPlan> {
    if !media.has_audio || mode == AudioMode::None {
        return None;
    }
    match mode {
        AudioMode::None => None,
        AudioMode::Aac => Some(AudioPlan::Aac),
        AudioMode::Copy => {
            let codec = media
                .audio_codec
                .as_deref()
                .unwrap_or("")
                .to_ascii_lowercase();
            // MP4 兼容性好的音轨直接复制；其余（pcm/flac/opus/vorbis/wmav2…）转 AAC 兜底
            if matches!(codec.as_str(), "aac" | "mp3" | "ac3" | "eac3" | "alac") {
                Some(AudioPlan::Copy)
            } else {
                Some(AudioPlan::Aac)
            }
        }
    }
}

fn encoder_args(
    job: &PipelineJob,
    _media: &MediaInfo,
    ow: usize,
    oh: usize,
    out_fps: f64,
    audio: Option<AudioPlan>,
    video_encoder: &str,
) -> Vec<OsString> {
    let mut a: Vec<OsString> = Vec::new();
    macro_rules! push {
        ($s:expr) => {
            a.push(OsString::from($s))
        };
    }
    for s in [
        "-hide_banner",
        "-loglevel",
        "error",
        "-y",
        "-f",
        "rawvideo",
        "-pix_fmt",
        "rgb24",
        "-s",
    ] {
        push!(s);
    }
    a.push(OsString::from(format!("{ow}x{oh}")));
    push!("-r");
    a.push(OsString::from(format!("{out_fps:.6}")));
    push!("-i");
    push!("-");
    if audio.is_some() {
        if let Some(s) = job.trim_start.filter(|s| *s > 0.0) {
            push!("-ss");
            a.push(OsString::from(format!("{s:.3}")));
        }
        if let Some(d) = job.trim_duration {
            push!("-t");
            a.push(OsString::from(format!("{d:.3}")));
        }
        push!("-i");
        a.push(job.input.clone().into_os_string());
    }
    push!("-map");
    push!("0:v:0");
    if audio.is_some() {
        push!("-map");
        push!("1:a?");
        push!("-map_metadata");
        push!("1");
    }
    let crf = job.crf.to_string();
    match video_encoder {
        "h264_nvenc" => {
            push!("-c:v");
            push!("h264_nvenc");
            push!("-preset");
            push!(nvenc_preset(&job.encoder_preset));
            push!("-rc");
            push!("vbr");
            push!("-cq");
            a.push(OsString::from(crf));
            push!("-b:v");
            push!("0");
        }
        "h264_qsv" => {
            push!("-c:v");
            push!("h264_qsv");
            push!("-preset");
            push!(qsv_preset(&job.encoder_preset));
            push!("-global_quality");
            a.push(OsString::from(crf));
        }
        "h264_amf" => {
            push!("-c:v");
            push!("h264_amf");
            push!("-quality");
            push!(amf_quality(&job.encoder_preset));
            push!("-rc");
            push!("cqp");
            push!("-qp_i");
            a.push(OsString::from(crf.clone()));
            push!("-qp_p");
            a.push(OsString::from(crf));
        }
        _ => {
            push!("-c:v");
            push!("libx264");
            push!("-preset");
            a.push(OsString::from(&job.encoder_preset));
            push!("-crf");
            a.push(OsString::from(crf));
        }
    }
    push!("-pix_fmt");
    push!("yuv420p");
    if ow % 2 != 0 || oh % 2 != 0 {
        // yuv420p 要求偶数宽高；奇数尺寸边缘补 1 像素
        push!("-vf");
        push!("pad=ceil(iw/2)*2:ceil(ih/2)*2");
    }
    match audio {
        Some(AudioPlan::Copy) => {
            push!("-c:a");
            push!("copy");
        }
        Some(AudioPlan::Aac) => {
            push!("-c:a");
            push!("aac");
            push!("-b:a");
            push!("192k");
        }
        None => {
            push!("-an");
        }
    }
    push!("-movflags");
    push!("+faststart");
    a.push(job.output.clone().into_os_string());
    a
}

// ---------------------------------------------------------------------------
// 编码写入器
// ---------------------------------------------------------------------------

struct Sink<'a> {
    worker: Option<&'a mut WorkerClient>,
    enc_tx: mpsc::SyncSender<Arc<Vec<u8>>>,
    writer_err: Arc<Mutex<Option<String>>>,
    enc_tail: Arc<Mutex<String>>,
    do_upscale: bool,
    /// 最终目标输出尺寸（宽, 高）；像素由模型输出经 Lanczos3 收尾到该尺寸。
    target: (usize, usize),
    last_out: Arc<Vec<u8>>,
    has_last: bool,
    n_out: u64,
}

impl Sink<'_> {
    fn write_enc(&mut self, bytes: Arc<Vec<u8>>) -> EngineResult<()> {
        if self.enc_tx.send(bytes).is_err() {
            let detail = self
                .writer_err
                .lock()
                .ok()
                .and_then(|g| g.clone())
                .unwrap_or_else(|| "编码写入线程已退出".into());
            let tail = tail_text(&self.enc_tail);
            return Err(EngineError::Ffmpeg(format!("{detail}；{tail}")));
        }
        Ok(())
    }

    /// 写入一帧（需要时先超分）。成功后 `last_out` 保存这一帧的最终输出，供 `emit_repeat` 复用。
    fn emit(&mut self, rgb: &[u8], w: usize, h: usize) -> EngineResult<()> {
        let out: Arc<Vec<u8>> = if self.do_upscale {
            let wc = self
                .worker
                .as_deref_mut()
                .ok_or_else(|| EngineError::Pipeline("需要超分但 worker 未启动".into()))?;
            let (up, uw, uh) = wc.upscale_ex(rgb, w, h).map_err(map_worker_error)?;
            let (tw, th) = self.target;
            if uw == tw && uh == th {
                Arc::new(up)
            } else if uw >= tw && uh >= th {
                // 模型变体只内置了一部分降采样，或超采样到 2× / 3× / 标准分辨率：剩余部分用 Lanczos 收尾
                Arc::new(downscale_rgb_to(&up, uw, uh, tw, th))
            } else {
                return Err(EngineError::Pipeline(format!(
                    "超分输出尺寸 {uw}×{uh} 与目标 {tw}×{th} 不匹配"
                )));
            }
        } else {
            Arc::new(rgb.to_vec())
        };
        self.write_enc(Arc::clone(&out))?;
        self.last_out = out;
        self.has_last = true;
        self.n_out += 1;
        Ok(())
    }

    /// 再写一次上一帧的最终输出（不重新推理）。
    fn emit_repeat(&mut self) -> EngineResult<()> {
        if !self.has_last {
            return Err(EngineError::Pipeline("没有可重复的帧".into()));
        }
        let last = Arc::clone(&self.last_out);
        self.write_enc(last)?;
        self.n_out += 1;
        Ok(())
    }
}

// 供测试访问的纯函数
#[allow(dead_code)]
pub(crate) fn encoder_args_for_test(
    job: &PipelineJob,
    media: &MediaInfo,
    ow: usize,
    oh: usize,
    fps: f64,
    video_encoder: &str,
) -> Vec<String> {
    let plan = audio_plan(job.audio_mode, media);
    encoder_args(job, media, ow, oh, fps, plan, video_encoder)
        .into_iter()
        .map(|s| s.to_string_lossy().into_owned())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use dxvideo_core::AudioMode;

    fn media(audio: Option<&str>) -> MediaInfo {
        MediaInfo {
            path: "in.mp4".into(),
            width: 1280,
            height: 720,
            fps: 30.0,
            duration_secs: 3.0,
            video_codec: "h264".into(),
            pix_fmt: Some("yuv420p".into()),
            video_bitrate_bps: None,
            nb_frames: Some(90),
            has_audio: audio.is_some(),
            audio_codec: audio.map(str::to_string),
            container: Some("mp4".into()),
            size_bytes: None,
        }
    }

    fn job(audio_mode: AudioMode) -> PipelineJob {
        PipelineJob {
            input: PathBuf::from("D:/in/clip.mp4"),
            output: PathBuf::from("D:/out/clip_clear.mp4"),
            upscale: None,
            interp: None,
            crf: 18,
            encoder_preset: "veryfast".into(),
            video_encoder: "auto".into(),
            audio_mode,
            scene_cut_threshold: 20.0,
            max_frames: None,
            trim_start: None,
            trim_duration: None,
            out_scale: None,
            out_size: None,
            verify: VerifyMode::Full,
        }
    }

    #[test]
    fn trim_adds_ss_and_t_to_audio_input() {
        let mut j = job(AudioMode::Copy);
        j.trim_start = Some(1.5);
        j.trim_duration = Some(2.0);
        let args = encoder_args_for_test(&j, &media(Some("aac")), 1280, 720, 30.0, "libx264");
        let s = args.join(" ");
        assert!(s.contains("-ss 1.500 -t 2.000 -i D:/in/clip.mp4"));
    }

    #[test]
    fn audio_plan_copies_compatible_and_transcodes_others() {
        assert_eq!(
            audio_plan(AudioMode::Copy, &media(Some("aac"))),
            Some(AudioPlan::Copy)
        );
        assert_eq!(
            audio_plan(AudioMode::Copy, &media(Some("pcm_s16le"))),
            Some(AudioPlan::Aac)
        );
        assert_eq!(
            audio_plan(AudioMode::Copy, &media(Some("opus"))),
            Some(AudioPlan::Aac)
        );
        assert_eq!(
            audio_plan(AudioMode::Aac, &media(Some("aac"))),
            Some(AudioPlan::Aac)
        );
        assert_eq!(audio_plan(AudioMode::Copy, &media(None)), None);
        assert_eq!(audio_plan(AudioMode::None, &media(Some("aac"))), None);
    }

    #[test]
    fn encoder_args_include_audio_copy_and_faststart() {
        let j = job(AudioMode::Copy);
        let m = media(Some("aac"));
        let args = encoder_args_for_test(&j, &m, 2560, 1440, 30.0, "libx264");
        let s = args.join(" ");
        assert!(s.contains("-s 2560x1440 -r 30.000000 -i - -i D:/in/clip.mp4"));
        assert!(s.contains("-map 0:v:0 -map 1:a?"));
        assert!(s.contains("-c:v libx264 -preset veryfast -crf 18 -pix_fmt yuv420p"));
        assert!(s.contains("-c:a copy"));
        assert!(s.ends_with("+faststart D:/out/clip_clear.mp4"));
        assert!(!s.contains("-vf pad="));
    }

    #[test]
    fn encoder_args_transcode_aac_for_pcm_and_skip_audio_when_none() {
        let j = job(AudioMode::Copy);
        let args = encoder_args_for_test(&j, &media(Some("pcm_s16le")), 1280, 720, 60.0, "libx264");
        let s = args.join(" ");
        assert!(s.contains("-c:a aac -b:a 192k"));
        assert!(s.contains("-r 60.000000"));

        let j = job(AudioMode::None);
        let args = encoder_args_for_test(&j, &media(Some("aac")), 1280, 720, 30.0, "libx264");
        let s = args.join(" ");
        assert!(!s.contains(" -i D:/in/clip.mp4"));
        assert!(!s.contains("-map 1:a?"));
        assert!(s.contains("-an"));
    }

    #[test]
    fn hardware_encoder_args_use_quality_mapping() {
        let j = job(AudioMode::None);
        let m = media(None);
        let nv = encoder_args_for_test(&j, &m, 1920, 1080, 60.0, "h264_nvenc").join(" ");
        assert!(nv.contains("-c:v h264_nvenc -preset p3 -rc vbr -cq 18 -b:v 0 -pix_fmt yuv420p"));
        assert!(!nv.contains("-crf"));
        let qsv = encoder_args_for_test(&j, &m, 1920, 1080, 30.0, "h264_qsv").join(" ");
        assert!(qsv.contains("-c:v h264_qsv -preset veryfast -global_quality 18"));
        let amf = encoder_args_for_test(&j, &m, 1920, 1080, 30.0, "h264_amf").join(" ");
        assert!(amf.contains("-c:v h264_amf -quality speed -rc cqp -qp_i 18 -qp_p 18"));
        // 所有编码器都保持 MP4 需要的 yuv420p 与 faststart
        for args in [nv, qsv, amf] {
            assert!(args.contains("-pix_fmt yuv420p"));
            assert!(args.contains("-movflags +faststart"));
        }
    }

    #[test]
    fn odd_output_dimensions_get_even_padding_filter() {
        let j = job(AudioMode::None);
        let args = encoder_args_for_test(&j, &media(None), 1281, 721, 30.0, "libx264");
        let s = args.join(" ");
        assert!(s.contains("-vf pad=ceil(iw/2)*2:ceil(ih/2)*2"));
    }

    #[test]
    fn progress_eta_and_fraction_are_sane() {
        let p = build_progress(Stage::Upscaling, 0.5, 45, 90, 45, 90, 10.0, 0, 0);
        assert_eq!(p.fraction_percent(), 50.0);
        assert_eq!(p.eta_secs, Some(10.0));
        assert_eq!(p.output_fps, 4.5);
        let done = build_progress(Stage::Done, 1.0, 90, 90, 180, 180, 20.0, 1, 2);
        assert_eq!(done.eta_secs, Some(0.0));
        assert_eq!(done.eta_text(), "0 秒");
    }

    #[test]
    fn read_frame_reports_truncation() {
        let mut data = std::io::Cursor::new(vec![1u8, 2, 3, 4, 5]);
        let mut buf = [0u8; 4];
        assert!(matches!(
            read_frame(&mut data, &mut buf).unwrap(),
            FrameRead::Frame
        ));
        assert_eq!(buf, [1, 2, 3, 4]);
        assert!(matches!(
            read_frame(&mut data, &mut buf).unwrap(),
            FrameRead::Truncated
        ));
        assert!(matches!(
            read_frame(&mut data, &mut buf).unwrap(),
            FrameRead::Eof
        ));
    }
}
