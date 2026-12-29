use std::collections::VecDeque;
use std::io::{BufRead, BufReader, Write};
use std::path::PathBuf;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{self, Receiver};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use thiserror::Error;

use crate::protocol::{decode_header, read_frame, write_frame, InitRequest, Request, Response};

#[derive(Debug, Error)]
pub enum WorkerError {
    #[error("启动推理进程失败：{0}")]
    Spawn(String),
    #[error("推理进程通信失败：{0}")]
    Transport(String),
    #[error("推理失败（{code}）：{message}")]
    Remote {
        code: String,
        message: String,
        oom: bool,
    },
}

impl WorkerError {
    pub fn is_oom(&self) -> bool {
        matches!(self, WorkerError::Remote { oom: true, .. })
    }
}

#[derive(Debug, Clone)]
pub struct WorkerConfig {
    pub exe: PathBuf,
    pub init: InitRequest,
    /// 单次请求最长等待；超时视为 worker 卡死并重启。
    pub request_timeout: Duration,
    /// 单个任务内最多重启几次。
    pub max_restarts: u32,
}

impl WorkerConfig {
    pub fn new(exe: PathBuf, init: InitRequest) -> Self {
        Self {
            exe,
            init,
            request_timeout: Duration::from_secs(180),
            max_restarts: 2,
        }
    }
}

/// worker 的单帧回包：成功为（输入帧, 输出帧）的 rgb24 字节，失败为错误文本。
type WorkerReply = Result<(Vec<u8>, Vec<u8>), String>;

struct Proc {
    child: Child,
    stdin: ChildStdin,
    rx: Receiver<WorkerReply>,
}

type LogTail = Arc<Mutex<VecDeque<String>>>;

pub struct WorkerClient {
    cfg: WorkerConfig,
    proc: Option<Proc>,
    log_tail: LogTail,
    restarts_used: u32,
}

impl WorkerClient {
    pub fn new(cfg: WorkerConfig) -> Self {
        Self {
            cfg,
            proc: None,
            log_tail: Arc::new(Mutex::new(VecDeque::new())),
            restarts_used: 0,
        }
    }

    pub fn restarts_used(&self) -> u32 {
        self.restarts_used
    }

    /// 启动 worker 并发送 Init；失败时回收进程。
    pub fn start(&mut self) -> Result<(), WorkerError> {
        let mut proc = self.spawn()?;
        match send_request(
            &mut proc,
            self.cfg.request_timeout,
            &Request::Init {
                init: self.cfg.init.clone(),
            },
            &[],
        ) {
            Ok((Response::Ready { .. }, _)) => {
                self.proc = Some(proc);
                Ok(())
            }
            Ok((Response::Error { code, message, oom }, _)) => {
                kill_child(&mut proc.child);
                Err(WorkerError::Remote { code, message, oom })
            }
            Ok((other, _)) => {
                kill_child(&mut proc.child);
                Err(WorkerError::Transport(format!(
                    "worker 初始化返回异常：{other:?}"
                )))
            }
            Err(e) => {
                kill_child(&mut proc.child);
                Err(WorkerError::Transport(e))
            }
        }
    }

    fn spawn(&self) -> Result<Proc, WorkerError> {
        let mut cmd = Command::new(&self.cfg.exe);
        cmd.stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            cmd.creation_flags(CREATE_NO_WINDOW);
        }
        let mut child = cmd
            .spawn()
            .map_err(|e| WorkerError::Spawn(format!("{}：{e}", self.cfg.exe.display())))?;

        let stdin = child
            .stdin
            .take()
            .ok_or_else(|| WorkerError::Spawn("无法取得 worker stdin".into()))?;
        let stdout = child
            .stdout
            .take()
            .ok_or_else(|| WorkerError::Spawn("无法取得 worker stdout".into()))?;
        let stderr = child.stderr.take();

        // 持续读 stderr，保留最近若干行用于崩溃诊断，避免管道写满阻塞 worker
        if let Some(stderr) = stderr {
            let tail = self.log_tail.clone();
            thread::spawn(move || {
                let r = BufReader::new(stderr);
                for line in r.lines().map_while(|l| l.ok()) {
                    // 不把高频推理日志塞进尾部缓冲，只留关键行
                    let is_panic = line.contains("panic");
                    if line.contains("init")
                        || line.contains("error")
                        || is_panic
                        || line.contains("ERROR")
                    {
                        if let Ok(mut t) = tail.lock() {
                            if t.len() >= 30 {
                                t.pop_front();
                            }
                            t.push_back(line.clone());
                        }
                    }
                    if is_panic {
                        eprintln!("[worker] {line}");
                    }
                }
            });
        }

        let (tx, rx) = mpsc::channel();
        thread::spawn(move || {
            let mut reader = BufReader::new(stdout);
            loop {
                match read_frame(&mut reader) {
                    Ok(Some((h, p))) => {
                        if tx.send(Ok((h, p))).is_err() {
                            break;
                        }
                    }
                    Ok(None) => {
                        let _ = tx.send(Err("worker 关闭了输出".into()));
                        break;
                    }
                    Err(e) => {
                        let _ = tx.send(Err(format!("读取 worker 输出失败：{e}")));
                        break;
                    }
                }
            }
        });

        Ok(Proc { child, stdin, rx })
    }

    pub fn upscale(
        &mut self,
        rgb: &[u8],
        width: usize,
        height: usize,
    ) -> Result<Vec<u8>, WorkerError> {
        self.upscale_ex(rgb, width, height).map(|(data, _, _)| data)
    }

    /// 超分一帧，同时返回 worker 报告的帧尺寸。
    /// 模型文件可能是内置降采样的变体（输出倍率低于模型原生倍率），调用方以返回尺寸为准。
    pub fn upscale_ex(
        &mut self,
        rgb: &[u8],
        width: usize,
        height: usize,
    ) -> Result<(Vec<u8>, usize, usize), WorkerError> {
        let req = Request::Upscale { width, height };
        self.call_with_recovery(&req, rgb)
    }

    pub fn interp(
        &mut self,
        a: &[u8],
        b: &[u8],
        width: usize,
        height: usize,
        timestep: f32,
    ) -> Result<Vec<u8>, WorkerError> {
        let mut payload = Vec::with_capacity(a.len() + b.len());
        payload.extend_from_slice(a);
        payload.extend_from_slice(b);
        let req = Request::Interp {
            width,
            height,
            timestep,
        };
        self.call_with_recovery(&req, &payload)
            .map(|(data, _, _)| data)
    }

    fn call_with_recovery(
        &mut self,
        req: &Request,
        payload: &[u8],
    ) -> Result<(Vec<u8>, usize, usize), WorkerError> {
        if self.proc.is_none() {
            self.start()?;
        }
        let mut last_err = None;
        for attempt in 0..=1 {
            let proc = self.proc.as_mut().expect("start() 已确保存在");
            match send_request(proc, self.cfg.request_timeout, req, payload) {
                Ok((Response::Frame { width, height, .. }, data)) => {
                    // 帧大小检查：调用方按 width*height*3 解释，这里不悄悄返回错位数据
                    if data.len() < width.saturating_mul(height).saturating_mul(3) {
                        let e = WorkerError::Transport(format!(
                            "worker 返回帧过小：{} < {}x{}x3",
                            data.len(),
                            width,
                            height
                        ));
                        last_err = Some(e);
                    } else {
                        return Ok((data, width, height));
                    }
                }
                Ok((Response::Error { code, message, oom }, _)) => {
                    return Err(WorkerError::Remote { code, message, oom });
                }
                Ok((other, _)) => {
                    last_err = Some(WorkerError::Transport(format!("意外的响应：{other:?}")));
                }
                Err(e) => {
                    last_err = Some(WorkerError::Transport(e));
                }
            }
            // 走到这里说明是传输层问题：杀掉 worker，按预算重启并重试同一帧
            if attempt == 0 && self.restarts_used < self.cfg.max_restarts {
                self.restarts_used += 1;
                let tail = self.stderr_tail_text();
                if !tail.is_empty() {
                    eprintln!("[worker] 最近日志：\n{tail}");
                }
                eprintln!(
                    "[worker] 推理进程异常，正在重启（第 {}/{} 次）",
                    self.restarts_used, self.cfg.max_restarts
                );
                self.kill();
                if let Err(e) = self.start() {
                    return Err(match last_err {
                        Some(prev) => WorkerError::Transport(format!("{prev}；重启失败：{e}")),
                        None => e,
                    });
                }
                continue;
            }
            break;
        }
        Err(last_err.unwrap_or_else(|| WorkerError::Transport("未知通信错误".into())))
    }

    fn stderr_tail_text(&self) -> String {
        self.log_tail
            .lock()
            .map(|t| t.iter().cloned().collect::<Vec<_>>().join("\n"))
            .unwrap_or_default()
    }

    fn kill(&mut self) {
        if let Some(mut proc) = self.proc.take() {
            // 先关 stdin 让 worker 有机会正常退出，再强杀
            drop(proc.stdin);
            kill_child(&mut proc.child);
        }
    }

    pub fn shutdown(&mut self) {
        if let Some(mut proc) = self.proc.take() {
            let _ = write_frame(&mut proc.stdin, &Request::Shutdown, &[]);
            let _ = proc.stdin.flush();
            // 给 500ms 正常退出，否则强杀
            let deadline = std::time::Instant::now() + Duration::from_millis(500);
            while std::time::Instant::now() < deadline {
                if let Ok(Some(_)) = proc.child.try_wait() {
                    return;
                }
                thread::sleep(Duration::from_millis(20));
            }
            kill_child(&mut proc.child);
        }
    }
}

impl Drop for WorkerClient {
    fn drop(&mut self) {
        self.shutdown();
    }
}

fn kill_child(child: &mut Child) {
    let _ = child.kill();
    let _ = child.wait();
}

fn send_request(
    proc: &mut Proc,
    timeout: Duration,
    req: &Request,
    payload: &[u8],
) -> Result<(Response, Vec<u8>), String> {
    write_frame(&mut proc.stdin, req, payload).map_err(|e| format!("写入 worker 失败：{e}"))?;
    proc.stdin
        .flush()
        .map_err(|e| format!("刷新 worker 失败：{e}"))?;
    match proc.rx.recv_timeout(timeout) {
        Ok(Ok((h, p))) => {
            let resp: Response = decode_header(&h).map_err(|e| format!("解析响应失败：{e}"))?;
            Ok((resp, p))
        }
        Ok(Err(e)) => Err(e),
        Err(mpsc::RecvTimeoutError::Timeout) => {
            Err(format!("等待推理结果超时（{} 秒）", timeout.as_secs()))
        }
        Err(mpsc::RecvTimeoutError::Disconnected) => Err("worker 已退出".into()),
    }
}
