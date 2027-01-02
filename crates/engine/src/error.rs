use thiserror::Error;

pub type EngineResult<T> = std::result::Result<T, EngineError>;

#[derive(Debug, Error)]
pub enum EngineError {
    #[error("找不到视频文件：{0}")]
    InputNotFound(String),
    #[error("无法读取视频信息：{0}")]
    Probe(String),
    #[error("这个输入不支持：{0}")]
    Unsupported(String),
    #[error("处理已取消")]
    Cancelled,
    #[error("处理失败：{0}")]
    Pipeline(String),
    #[error("编码或解码进程出错：{0}")]
    Ffmpeg(String),
    #[error("推理失败：{0}")]
    Inference(String),
    #[error("输出失败：{0}")]
    Output(String),
    #[error("输出校验失败：{0}")]
    Verify(String),
    #[error("读写文件失败：{0}")]
    Io(#[from] std::io::Error),
}

impl EngineError {
    /// 面向普通用户的一句话（不含技术名词），供 CLI 摘要与以后界面直接使用。
    pub fn user_message_zh(&self) -> String {
        match self {
            EngineError::InputNotFound(_) => "这个文件找不到了，可能被移动或删除了。".into(),
            EngineError::Probe(_) => "这个视频打不开，可能已损坏或格式不支持。".into(),
            EngineError::Unsupported(m) => format!("这个视频暂时处理不了：{m}"),
            EngineError::Cancelled => "已取消，没有生成文件。".into(),
            EngineError::Inference(m) if m.contains("显存不足") => {
                "显卡内存不够用了，换个方案或先关掉其他占用显卡的程序再试。".into()
            }
            EngineError::Inference(_) => "这个视频处理失败了，换个方案试试。".into(),
            EngineError::Verify(_) => {
                "生成的视频校验没通过，已删除半成品并保留原视频；请重试或换个方案。".into()
            }
            EngineError::Ffmpeg(_) | EngineError::Pipeline(_) | EngineError::Output(_) => {
                "这个视频处理失败了，换个方案试试。".into()
            }
            EngineError::Io(_) => "读写文件出错了，检查一下磁盘空间和文件夹权限。".into(),
        }
    }

    /// 是否值得让用户重试。
    pub fn retryable(&self) -> bool {
        !matches!(
            self,
            EngineError::InputNotFound(_) | EngineError::Unsupported(_) | EngineError::Cancelled
        )
    }

    /// 结构化错误代码（CLI JSON / 批量状态用）。
    pub fn code(&self) -> &'static str {
        match self {
            EngineError::InputNotFound(_) => "input_not_found",
            EngineError::Probe(_) => "probe_failed",
            EngineError::Unsupported(_) => "unsupported",
            EngineError::Cancelled => "cancelled",
            EngineError::Pipeline(_) => "pipeline_failed",
            EngineError::Ffmpeg(_) => "ffmpeg_failed",
            EngineError::Inference(_) => "inference_failed",
            EngineError::Output(_) => "output_failed",
            EngineError::Verify(_) => "verify_failed",
            EngineError::Io(_) => "io_error",
        }
    }
}
