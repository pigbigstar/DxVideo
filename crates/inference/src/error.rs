use thiserror::Error;

pub type InferenceResult<T> = std::result::Result<T, InferenceError>;

#[derive(Debug, Error)]
pub enum InferenceError {
    #[error("加载运行库失败：{0}")]
    Runtime(String),
    #[error("加载模型失败：{0}")]
    ModelLoad(String),
    #[error("模型推理失败：{0}")]
    Run(String),
    #[error("显存不足：{0}")]
    OutOfMemory(String),
    #[error("模型文件不存在：{0}")]
    ModelMissing(String),
    #[error("模型文件校验失败：{0}")]
    Checksum(String),
    #[error("模型尚未就绪：{0}")]
    ModelNotReady(String),
    #[error("下载失败：{0}")]
    Download(String),
    #[error("参数错误：{0}")]
    InvalidInput(String),
    #[error("读写文件失败：{0}")]
    Io(#[from] std::io::Error),
}

impl InferenceError {
    pub fn is_oom(&self) -> bool {
        matches!(self, InferenceError::OutOfMemory(_))
    }
}

/// 把 ORT 的错误文本分类成“显存不足”或普通推理失败。
/// DirectML/D3D12 在不同驱动下文案不一致，这里集中维护关键字。
pub(crate) fn classify_run_error(message: String) -> InferenceError {
    let m = message.to_ascii_lowercase();
    const OOM_HINTS: [&str; 9] = [
        "out of memory",
        "outofmemory",
        "e_outofmemory",
        "e_no_video_memory",
        "bad_alloc",
        "not enough memory",
        "alloc.*fail",
        "failed to allocate",
        "insufficient memory",
    ];
    if OOM_HINTS.iter().any(|h| m.contains(h)) {
        InferenceError::OutOfMemory(message)
    } else {
        InferenceError::Run(message)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn oom_hints_are_classified() {
        for s in [
            "D3D12 ERROR: E_OUTOFMEMORY",
            "failed to allocate 123 MB",
            "std::bad_alloc",
            "Not enough memory to run",
        ] {
            assert!(classify_run_error(s.into()).is_oom(), "{s}");
        }
        assert!(!classify_run_error("invalid input shape".into()).is_oom());
    }
}
