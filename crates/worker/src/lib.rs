//! DxVideo 推理 worker。
//!
//! 推理跑在独立子进程里：显存爆了、驱动崩了，只杀 worker，主程序（CLI / 界面）不退出，
//! 由 [`WorkerClient`] 自动重启并重试当前帧。

pub mod client;
pub mod protocol;

pub use client::{WorkerClient, WorkerConfig, WorkerError};
pub use protocol::{InitRequest, InterpInit, Request, Response, UpscaleInit};
