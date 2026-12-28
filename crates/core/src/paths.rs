use std::path::PathBuf;

/// 运行时数据目录：`%LOCALAPPDATA%\10VE`；测试可用 `10VE_DATA_DIR` 覆盖。
pub fn data_dir() -> PathBuf {
    if let Ok(v) = std::env::var("10VE_DATA_DIR") {
        if !v.trim().is_empty() {
            return PathBuf::from(v);
        }
    }
    let base = std::env::var("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(|_| std::env::temp_dir());
    base.join("10VE")
}

pub fn models_dir() -> PathBuf {
    data_dir().join("models")
}

pub fn runtime_dir() -> PathBuf {
    data_dir().join("runtime")
}

pub fn settings_path() -> PathBuf {
    data_dir().join("settings.json")
}

pub fn presets_path() -> PathBuf {
    data_dir().join("presets.json")
}

pub fn tasks_path() -> PathBuf {
    data_dir().join("tasks.json")
}

pub fn logs_dir() -> PathBuf {
    data_dir().join("logs")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_are_under_data_dir() {
        // 不修改进程环境，避免并行测试互相干扰；只检查拼接关系。
        for p in [
            models_dir(),
            runtime_dir(),
            settings_path(),
            presets_path(),
            tasks_path(),
            logs_dir(),
        ] {
            assert!(
                p.starts_with(data_dir()),
                "{} 不在 data_dir 下",
                p.display()
            );
        }
    }
}
