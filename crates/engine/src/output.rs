use std::path::{Path, PathBuf};

use crate::error::{EngineError, EngineResult};

/// 给定输入、输出目录和后缀，生成不冲突的输出路径：
/// `<目录>/<原名><后缀>.mp4`；若已存在（或与输入同路径），依次尝试 `_2`、`_3`…
pub fn resolve_output_path(
    input: &Path,
    output_dir: Option<&Path>,
    suffix: &str,
) -> EngineResult<PathBuf> {
    let stem = input
        .file_stem()
        .and_then(|s| s.to_str())
        .filter(|s| !s.is_empty())
        .ok_or_else(|| EngineError::Unsupported("无法从文件名得到输出名".into()))?;
    let dir = output_dir
        .map(Path::to_path_buf)
        .or_else(|| input.parent().map(Path::to_path_buf))
        .unwrap_or_else(|| PathBuf::from("."));
    let base = format!("{stem}{suffix}");
    let candidate = dir.join(format!("{base}.mp4"));
    unique_output_path(&candidate, Some(input))
}

/// 固定输出路径（批量模式用）：`<目录>/<原名><后缀>.mp4`，不自动追加 `_2`。
/// 用于断点续跑时稳定定位「同一个输入对应的输出」；与输入同路径时返回错误（不会覆盖原素材）。
pub fn deterministic_output_path(
    input: &Path,
    output_dir: Option<&Path>,
    suffix: &str,
) -> EngineResult<PathBuf> {
    let stem = input
        .file_stem()
        .and_then(|s| s.to_str())
        .filter(|s| !s.is_empty())
        .ok_or_else(|| EngineError::Unsupported("无法从文件名得到输出名".into()))?;
    let dir = output_dir
        .map(Path::to_path_buf)
        .or_else(|| input.parent().map(Path::to_path_buf))
        .unwrap_or_else(|| PathBuf::from("."));
    let candidate = dir.join(format!("{stem}{suffix}.mp4"));
    if same_path(&candidate, input) {
        return Err(EngineError::Output(format!(
            "输出路径和输入相同，不会覆盖原视频：{}",
            candidate.display()
        )));
    }
    Ok(candidate)
}

fn same_path(a: &Path, b: &Path) -> bool {
    match (std::fs::canonicalize(a), std::fs::canonicalize(b)) {
        (Ok(x), Ok(y)) => x == y,
        _ => a == b,
    }
}

/// 若 `candidate` 已存在或等于 `input`，在扩展名前追加 `_2`、`_3`…（最多到 9999）。
pub fn unique_output_path(candidate: &Path, input: Option<&Path>) -> EngineResult<PathBuf> {
    let dir = candidate.parent().unwrap_or_else(|| Path::new("."));
    let stem = candidate
        .file_stem()
        .and_then(|s| s.to_str())
        .ok_or_else(|| EngineError::Output(format!("无效的输出路径：{}", candidate.display())))?;
    let ext = candidate
        .extension()
        .and_then(|s| s.to_str())
        .unwrap_or("mp4");
    let same = |a: &Path, b: &Path| -> bool {
        match (std::fs::canonicalize(a), std::fs::canonicalize(b)) {
            (Ok(x), Ok(y)) => x == y,
            _ => a == b,
        }
    };
    for n in 1..=9999u32 {
        let name = if n == 1 {
            format!("{stem}.{ext}")
        } else {
            format!("{stem}_{n}.{ext}")
        };
        let p = dir.join(name);
        let conflict = p.exists() || input.map(|i| same(&p, i)).unwrap_or(false);
        if !conflict {
            return Ok(p);
        }
    }
    Err(EngineError::Output(format!(
        "同名输出文件太多：{}",
        candidate.display()
    )))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_basic_output_path() {
        let dir = std::env::temp_dir().join(format!("dxvideo-out-basic-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let input = dir.join("holiday.mp4");
        std::fs::write(&input, b"x").unwrap();
        let out = resolve_output_path(&input, None, "_enhanced").unwrap();
        assert_eq!(out, dir.join("holiday_enhanced.mp4"));
    }

    #[test]
    fn avoids_overwriting_existing_and_input() {
        let dir = std::env::temp_dir().join(format!("dxvideo-out-dup-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let input = dir.join("clip.mp4");
        std::fs::write(&input, b"x").unwrap();
        std::fs::write(dir.join("clip_enhanced.mp4"), b"old").unwrap();
        let out = resolve_output_path(&input, None, "_enhanced").unwrap();
        assert_eq!(out, dir.join("clip_enhanced_2.mp4"));
        // 后缀为空时不能覆盖输入文件本身
        let out2 = resolve_output_path(&input, None, "").unwrap();
        assert_eq!(out2, dir.join("clip_2.mp4"));
    }

    #[test]
    fn respects_output_dir() {
        let dir = std::env::temp_dir().join(format!("dxvideo-out-dir-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let out_dir = dir.join("out");
        std::fs::create_dir_all(&out_dir).unwrap();
        let input = dir.join("a.mov");
        std::fs::write(&input, b"x").unwrap();
        let out = resolve_output_path(&input, Some(&out_dir), "_clear").unwrap();
        assert_eq!(out, out_dir.join("a_clear.mp4"));
    }
}
