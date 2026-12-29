use std::path::PathBuf;

/// 读环境变量（新名字优先，兼容旧 `10VE_*` 名字）。
pub fn env_compat(new_key: &str, legacy_key: &str) -> Option<String> {
    for key in [new_key, legacy_key] {
        if let Ok(v) = std::env::var(key) {
            let t = v.trim().to_string();
            if !t.is_empty() {
                return Some(t);
            }
        }
    }
    None
}

/// 旧版（10VE）数据目录：`%LOCALAPPDATA%\10VE`。
pub fn legacy_data_dir() -> PathBuf {
    let base = std::env::var("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(|_| std::env::temp_dir());
    base.join("10VE")
}

/// 运行时数据目录：`%LOCALAPPDATA%\DxVideo`；测试可用 `DXVIDEO_DATA_DIR` 覆盖。
pub fn data_dir() -> PathBuf {
    if let Some(v) = env_compat("DXVIDEO_DATA_DIR", "10VE_DATA_DIR") {
        return PathBuf::from(v);
    }
    let base = std::env::var("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(|_| std::env::temp_dir());
    base.join("DxVideo")
}

/// 首次以 DxVideo 启动时，把旧数据目录里的设置/预设/任务记录拷过来（旧目录保留，不删）。
/// 仅在使用默认数据目录（没有设置 DXVIDEO_DATA_DIR / 10VE_DATA_DIR）时执行。
pub fn migrate_legacy_data() {
    if std::env::var("DXVIDEO_DATA_DIR").is_ok() || std::env::var("10VE_DATA_DIR").is_ok() {
        return;
    }
    let old = legacy_data_dir();
    let new = data_dir();
    if !old.is_dir() || old == new {
        return;
    }
    let _ = std::fs::create_dir_all(&new);
    for name in ["settings.json", "presets.json", "tasks.json"] {
        let src = old.join(name);
        let dst = new.join(name);
        if src.is_file() && !dst.exists() {
            let _ = std::fs::copy(&src, &dst);
        }
    }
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
