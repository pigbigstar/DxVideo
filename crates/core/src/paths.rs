use std::path::{Path, PathBuf};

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

/// 当前可执行文件所在目录（失败时退回当前目录）。
pub fn exe_dir() -> PathBuf {
    std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(PathBuf::from))
        .unwrap_or_else(|| PathBuf::from("."))
}

/// 读 `DXVIDEO_*` 环境变量（兼容旧 `10VE_*` 名字）并转成路径。
pub fn env_path(new_key: &str) -> Option<PathBuf> {
    let legacy = new_key
        .strip_prefix("DXVIDEO_")
        .map(|rest| format!("10VE_{rest}"))
        .unwrap_or_default();
    env_compat(new_key, &legacy).map(PathBuf::from)
}

fn exe_file(name: &str) -> String {
    if cfg!(windows) && Path::new(name).extension().is_none() {
        format!("{name}.exe")
    } else {
        name.to_string()
    }
}

fn nonempty(s: Option<&str>) -> Option<&str> {
    s.map(str::trim).filter(|s| !s.is_empty())
}

/// 解析 `models/` 目录：环境变量 → exe 同目录 `models/`（绿色版随包）→ 设置 → 数据目录
/// `%LOCALAPPDATA%\DxVideo\models`。便携版里运行时会优先用随包模型，而不是 AppData。
pub fn resolve_models_dir(env_dir: Option<PathBuf>, from_settings: Option<&str>) -> PathBuf {
    resolve_models_dir_in(&exe_dir(), env_dir, from_settings)
}

/// 同 [`resolve_models_dir`]，但显式传入 exe 所在目录（便于单测）。
pub fn resolve_models_dir_in(
    exe_dir: &Path,
    env_dir: Option<PathBuf>,
    from_settings: Option<&str>,
) -> PathBuf {
    if let Some(p) = env_dir {
        return p;
    }
    let bundled = exe_dir.join("models");
    if bundled.is_dir() {
        return bundled;
    }
    if let Some(s) = nonempty(from_settings) {
        return PathBuf::from(s);
    }
    models_dir()
}

/// 解析 ONNX Runtime 运行库：环境变量 → exe 同目录 `onnxruntime.dll`（绿色版随包）→ 设置
/// → 数据目录 `runtime/onnxruntime.dll`。
pub fn resolve_runtime_dll(env_dll: Option<PathBuf>, from_settings: Option<&str>) -> PathBuf {
    resolve_runtime_dll_in(&exe_dir(), env_dll, from_settings)
}

/// 同 [`resolve_runtime_dll`]，但显式传入 exe 所在目录（便于单测）。
pub fn resolve_runtime_dll_in(
    exe_dir: &Path,
    env_dll: Option<PathBuf>,
    from_settings: Option<&str>,
) -> PathBuf {
    if let Some(p) = env_dll {
        return p;
    }
    let bundled = exe_dir.join(exe_file("onnxruntime.dll"));
    if bundled.is_file() {
        return bundled;
    }
    if let Some(s) = nonempty(from_settings) {
        return PathBuf::from(s);
    }
    runtime_dir().join(exe_file("onnxruntime.dll"))
}

/// 解析推理进程：环境变量 → exe 同目录 `dxvideo-worker(.exe)`。
/// 即使不存在也返回 exe 同目录路径，方便错误提示指向正确位置。
pub fn resolve_worker(env_path: Option<PathBuf>) -> PathBuf {
    if let Some(p) = env_path {
        return p;
    }
    exe_dir().join(exe_file("dxvideo-worker"))
}

/// 在给定目录布局下查找外部工具（ffmpeg / ffprobe），便于单测。
/// 顺序：环境变量 → exe 同目录 → exe 同目录 `ffmpeg/` → 设置 → 常见安装位置 → PATH 裸名字。
pub fn locate_tool_in(
    exe_dir: &Path,
    name: &str,
    env_key: &str,
    from_settings: Option<&str>,
) -> PathBuf {
    if let Some(p) = env_path(env_key) {
        return p;
    }
    let file = exe_file(name);
    let mut candidates = vec![exe_dir.join(&file), exe_dir.join("ffmpeg").join(&file)];
    if let Ok(pf) = std::env::var("ProgramFiles") {
        candidates.push(Path::new(&pf).join("FFmpeg").join("bin").join(&file));
        candidates.push(Path::new(&pf).join("FFmpeg").join(&file));
    }
    if let Ok(pf86) = std::env::var("ProgramFiles(x86)") {
        candidates.push(Path::new(&pf86).join("FFmpeg").join("bin").join(&file));
        candidates.push(Path::new(&pf86).join("FFmpeg").join(&file));
    }
    for dir in ["C:/ffmpeg/bin", "C:/ffmpeg"] {
        candidates.push(Path::new(dir).join(&file));
    }
    for c in &candidates[..2] {
        if c.is_file() {
            return c.clone();
        }
    }
    if let Some(s) = nonempty(from_settings) {
        return PathBuf::from(s);
    }
    for c in &candidates[2..] {
        if c.is_file() {
            return c.clone();
        }
    }
    PathBuf::from(name)
}

/// 解析 ffmpeg / ffprobe：环境变量 → exe 同目录（含 `ffmpeg/` 子目录）→ 设置 → 常见安装位置 → PATH。
pub fn locate_tool(name: &str, env_key: &str, from_settings: Option<&str>) -> PathBuf {
    locate_tool_in(&exe_dir(), name, env_key, from_settings)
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

    fn tmp_dir(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("dxvideo-paths-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn portable_sidecar_wins_over_settings() {
        let exe = tmp_dir("portable");
        std::fs::create_dir_all(exe.join("models")).unwrap();
        std::fs::write(exe.join("onnxruntime.dll"), b"x").unwrap();
        std::fs::create_dir_all(exe.join("ffmpeg")).unwrap();
        std::fs::write(exe.join("ffmpeg").join(exe_file("ffmpeg")), b"x").unwrap();
        std::fs::write(exe.join(exe_file("ffprobe")), b"x").unwrap();

        // 环境变量仍然最优先
        let env_models = tmp_dir("env-models");
        assert_eq!(
            resolve_models_dir_in(&exe, Some(env_models.clone()), Some("D:/settings/models")),
            env_models
        );
        // 没有环境变量时，exe 同目录 models 优先于设置里的旧路径
        assert_eq!(
            resolve_models_dir_in(&exe, None, Some("D:/settings/models")),
            exe.join("models")
        );
        // exe 同目录 onnxruntime.dll 优先于设置
        assert_eq!(
            resolve_runtime_dll_in(&exe, None, Some("D:/settings/onnxruntime.dll")),
            exe.join(exe_file("onnxruntime.dll"))
        );
        // 没有随包 models 时回退设置
        let empty = tmp_dir("empty");
        assert_eq!(
            resolve_models_dir_in(&empty, None, Some("D:/settings/models")),
            PathBuf::from("D:/settings/models")
        );
        // ffmpeg 优先 exe 同目录与 ffmpeg/ 子目录；ffprobe 优先 exe 同目录
        assert_eq!(
            locate_tool_in(
                &exe,
                "ffmpeg",
                "DXVIDEO_TEST_UNSET_FFMPEG",
                Some("D:/x/ffmpeg.exe")
            ),
            exe.join("ffmpeg").join(exe_file("ffmpeg"))
        );
        assert_eq!(
            locate_tool_in(
                &exe,
                "ffprobe",
                "DXVIDEO_TEST_UNSET_FFPROBE",
                Some("D:/x/ffprobe.exe")
            ),
            exe.join(exe_file("ffprobe"))
        );
    }
}
