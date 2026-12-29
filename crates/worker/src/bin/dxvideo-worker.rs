//! 推理 worker 可执行文件：stdin/stdout 跑帧协议，stderr 打日志。
//! 用法：`dxvideo-worker`（由主程序拉起，不面向用户直接运行）。

use std::io::{self, BufReader, BufWriter, Write};
use std::path::Path;
use std::time::Instant;

use dxvideo_inference::{InterpEngine, InterpOptions, Runtime, UpscaleEngine, UpscaleOptions};
use dxvideo_worker::protocol::{
    decode_header, read_frame, write_frame, InitRequest, Request, Response,
};

struct Worker {
    runtime: Option<(String, i32, Runtime)>,
    upscale: Option<UpscaleEngine>,
    interp: Option<InterpEngine>,
}

impl Worker {
    fn new() -> Self {
        Self {
            runtime: None,
            upscale: None,
            interp: None,
        }
    }

    fn init(&mut self, init: &InitRequest) -> Result<(), (String, String, bool)> {
        // 保留旧引擎直到新运行库就绪，失败时旧状态也不影响（客户端会重启）
        self.upscale = None;
        self.interp = None;
        let runtime = match &self.runtime {
            Some((dll, dev, rt)) if dll == &init.runtime_dll && *dev == init.device_id => {
                rt.clone()
            }
            _ => {
                let rt = Runtime::init(Path::new(&init.runtime_dll), init.device_id)
                    .map_err(|e| ("runtime".to_string(), e.to_string(), false))?;
                self.runtime = Some((init.runtime_dll.clone(), init.device_id, rt.clone()));
                rt
            }
        };
        if let Some(u) = &init.upscale {
            let engine = UpscaleEngine::new(
                &runtime,
                Path::new(&u.model_path),
                UpscaleOptions::new(u.tile, u.tile_pad, u.scale, init.device_id),
            )
            .map_err(|e| ("model_load".to_string(), e.to_string(), e.is_oom()))?;
            self.upscale = Some(engine);
        }
        if let Some(i) = &init.interp {
            let engine = InterpEngine::new(
                &runtime,
                Path::new(&i.model_path),
                InterpOptions {
                    pad_multiple: i.pad_multiple as usize,
                    device_id: init.device_id,
                },
            )
            .map_err(|e| ("model_load".to_string(), e.to_string(), e.is_oom()))?;
            self.interp = Some(engine);
        }
        Ok(())
    }

    fn handle(&mut self, req: Request, payload: &[u8]) -> (Response, Vec<u8>, bool) {
        // bool = 是否退出
        match req {
            Request::Init { init } => match self.init(&init) {
                Ok(()) => {
                    eprintln!(
                        "[worker] init ok: device={} upscale={} interp={}",
                        init.device_id,
                        self.upscale.is_some(),
                        self.interp.is_some()
                    );
                    (
                        Response::Ready {
                            upscale: self.upscale.is_some(),
                            interp: self.interp.is_some(),
                            device_id: init.device_id,
                        },
                        Vec::new(),
                        false,
                    )
                }
                Err((code, message, oom)) => {
                    (Response::Error { code, message, oom }, Vec::new(), false)
                }
            },
            Request::Ping => (Response::Pong, Vec::new(), false),
            Request::Shutdown => (Response::Bye, Vec::new(), true),
            Request::Upscale { width, height } => {
                let Some(engine) = self.upscale.as_mut() else {
                    return err("not_initialized", "worker 未加载超分模型", false);
                };
                let expect = width.saturating_mul(height).saturating_mul(3);
                if payload.len() != expect {
                    return err(
                        "bad_payload",
                        &format!(
                            "输入帧大小 {} 与 {width}x{height} 不符（期望 {expect}）",
                            payload.len()
                        ),
                        false,
                    );
                }
                let t = Instant::now();
                match engine.upscale(payload, width, height) {
                    Ok(out) => {
                        let s = engine.scale();
                        (
                            Response::Frame {
                                width: width * s,
                                height: height * s,
                                ms: t.elapsed().as_secs_f64() * 1000.0,
                            },
                            out,
                            false,
                        )
                    }
                    Err(e) => err(
                        if e.is_oom() { "oom" } else { "run" },
                        &e.to_string(),
                        e.is_oom(),
                    ),
                }
            }
            Request::Interp {
                width,
                height,
                timestep,
            } => {
                let Some(engine) = self.interp.as_mut() else {
                    return err("not_initialized", "worker 未加载补帧模型", false);
                };
                let one = width.saturating_mul(height).saturating_mul(3);
                if payload.len() != one * 2 {
                    return err(
                        "bad_payload",
                        &format!(
                            "输入帧对大小 {} 与 {width}x{height}×2 不符（期望 {}）",
                            payload.len(),
                            one * 2
                        ),
                        false,
                    );
                }
                let (a, b) = payload.split_at(one);
                let t = Instant::now();
                match engine.interp(a, b, width, height, timestep) {
                    Ok(out) => (
                        Response::Frame {
                            width,
                            height,
                            ms: t.elapsed().as_secs_f64() * 1000.0,
                        },
                        out,
                        false,
                    ),
                    Err(e) => err(
                        if e.is_oom() { "oom" } else { "run" },
                        &e.to_string(),
                        e.is_oom(),
                    ),
                }
            }
        }
    }
}

fn err(code: &str, message: &str, oom: bool) -> (Response, Vec<u8>, bool) {
    (
        Response::Error {
            code: code.to_string(),
            message: message.to_string(),
            oom,
        },
        Vec::new(),
        false,
    )
}

fn main() {
    let stdin = io::stdin();
    let stdout = io::stdout();
    let mut reader = BufReader::new(stdin.lock());
    let mut writer = BufWriter::new(stdout.lock());
    let mut worker = Worker::new();

    loop {
        let (header, payload) = match read_frame(&mut reader) {
            Ok(Some(v)) => v,
            Ok(None) => break, // 主程序关闭 stdin：正常退出
            Err(e) => {
                eprintln!("[worker] protocol read error: {e}");
                std::process::exit(3);
            }
        };
        let req: Request = match decode_header(&header) {
            Ok(r) => r,
            Err(e) => {
                let resp = Response::Error {
                    code: "bad_request".into(),
                    message: format!("无法解析请求：{e}"),
                    oom: false,
                };
                let _ = write_frame(&mut writer, &resp, &[]);
                continue;
            }
        };
        let (resp, out_payload, exit) = worker.handle(req, &payload);
        if let Err(e) = write_frame(&mut writer, &resp, &out_payload) {
            eprintln!("[worker] protocol write error: {e}");
            let _ = writer.flush();
            std::process::exit(4);
        }
        if exit {
            // 直接退出进程：跳过 GPU/ORT 会话的析构（DirectML 设备释放要 3 秒左右，
            // 而这之后不会再有请求；进程退出后显存由系统立即回收）。
            let _ = writer.flush();
            std::process::exit(0);
        }
    }
}
