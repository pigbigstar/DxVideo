use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Duration;

use dxvideo_core::ModelSpec;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::error::{InferenceError, InferenceResult};

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ModelFileState {
    /// 已就绪且校验通过。
    Ready,
    /// 文件不存在。
    Missing,
    /// 文件存在但大小或 sha256 不符。
    Corrupt,
    /// 模型尚未验证（pending，无文件信息）。
    NotReady,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ModelStatusInfo {
    pub id: String,
    pub state: ModelFileState,
    pub path: Option<String>,
    #[serde(default)]
    pub detail: Option<String>,
}

pub fn model_path(models_dir: &Path, spec: &ModelSpec) -> InferenceResult<PathBuf> {
    if !spec.is_ready() {
        return Err(InferenceError::ModelNotReady(spec.id.clone()));
    }
    let rel = spec
        .file
        .as_deref()
        .ok_or_else(|| InferenceError::ModelNotReady(spec.id.clone()))?;
    Ok(models_dir.join(rel))
}

/// 校验文件大小与 sha256。
pub fn verify_model_file(path: &Path, spec: &ModelSpec) -> InferenceResult<()> {
    let expected_sha = spec
        .sha256
        .as_deref()
        .ok_or_else(|| InferenceError::ModelNotReady(spec.id.clone()))?;
    let meta = fs::metadata(path).map_err(|_| {
        InferenceError::ModelMissing(format!("模型 {} 不在 {}", spec.id, path.display()))
    })?;
    if let Some(expected_size) = spec.size_bytes {
        if meta.len() != expected_size {
            return Err(InferenceError::Checksum(format!(
                "{} 大小不符：期望 {expected_size} 字节，实际 {} 字节",
                spec.id,
                meta.len()
            )));
        }
    }
    let actual = sha256_file(path)?;
    if !actual.eq_ignore_ascii_case(expected_sha) {
        return Err(InferenceError::Checksum(format!(
            "{} 的 sha256 不符：期望 {expected_sha}，实际 {actual}",
            spec.id
        )));
    }
    Ok(())
}

pub fn sha256_file(path: &Path) -> InferenceResult<String> {
    let mut f = File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; 1 << 20];
    loop {
        let n = f.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(hex_lower(&hasher.finalize()))
}

fn hex_lower(bytes: &[u8]) -> String {
    let mut s = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        use std::fmt::Write as _;
        let _ = write!(s, "{b:02x}");
    }
    s
}

/// 确认模型已存在且完整，返回模型绝对/完整路径。
pub fn ensure_model(models_dir: &Path, spec: &ModelSpec) -> InferenceResult<PathBuf> {
    let path = model_path(models_dir, spec)?;
    verify_model_file(&path, spec)?;
    Ok(path)
}

/// 校验任意模型文件（规范文件或变体）的大小与 sha256。
fn verify_file(
    path: &Path,
    id: &str,
    sha256: &str,
    size_bytes: Option<u64>,
) -> InferenceResult<()> {
    let meta = fs::metadata(path)
        .map_err(|_| InferenceError::ModelMissing(format!("模型 {id} 不在 {}", path.display())))?;
    if let Some(expected_size) = size_bytes {
        if meta.len() != expected_size {
            return Err(InferenceError::Checksum(format!(
                "{id} 大小不符：期望 {expected_size} 字节，实际 {} 字节",
                meta.len()
            )));
        }
    }
    let actual = sha256_file(path)?;
    if !actual.eq_ignore_ascii_case(sha256) {
        return Err(InferenceError::Checksum(format!(
            "{id} 的 sha256 不符：期望 {sha256}，实际 {actual}"
        )));
    }
    Ok(())
}

/// 按需选择模型文件的降采样变体：
/// `downscale` = 模型倍率 / 目标输出倍率。在 `spec.variants` 中挑能整除 downscale 的最大倍率，
/// 返回 (变体路径, 该变体已内置的缩小倍率)；没有变体或变体文件缺失时退回规范文件与 1
/// （剩余缩小由 CPU 完成，功能不受影响）。
pub fn ensure_upscale_variant(
    models_dir: &Path,
    spec: &ModelSpec,
    downscale: u32,
) -> InferenceResult<(PathBuf, u32)> {
    if downscale > 1 {
        let mut best: Option<(u32, &dxvideo_core::catalog::ModelVariant)> = None;
        for (key, variant) in &spec.variants {
            let Ok(factor) = key.parse::<u32>() else {
                continue;
            };
            if factor < 2 || !downscale.is_multiple_of(factor) {
                continue;
            }
            if best.is_none_or(|(b, _)| factor > b) {
                best = Some((factor, variant));
            }
        }
        if let Some((factor, variant)) = best {
            let path = models_dir.join(&variant.file);
            if path.is_file() {
                verify_file(
                    &path,
                    &format!("{}（{}× 变体）", spec.id, factor),
                    &variant.sha256,
                    variant.size_bytes,
                )?;
                return Ok((path, factor));
            }
        }
    }
    let path = ensure_model(models_dir, spec)?;
    Ok((path, 1))
}

/// 不计算哈希的快速状态查询（界面列表用）；体积不符直接判 Corrupt，体积相同再算哈希。
pub fn model_status(models_dir: &Path, spec: &ModelSpec) -> ModelStatusInfo {
    let path = match model_path(models_dir, spec) {
        Ok(p) => p,
        Err(_) => {
            return ModelStatusInfo {
                id: spec.id.clone(),
                state: ModelFileState::NotReady,
                path: None,
                detail: Some("尚未提供 ONNX 权重".into()),
            }
        }
    };
    let p_str = path.to_string_lossy().to_string();
    match verify_model_file(&path, spec) {
        Ok(()) => ModelStatusInfo {
            id: spec.id.clone(),
            state: ModelFileState::Ready,
            path: Some(p_str),
            detail: None,
        },
        Err(InferenceError::ModelMissing(_)) => ModelStatusInfo {
            id: spec.id.clone(),
            state: ModelFileState::Missing,
            path: Some(p_str),
            detail: Some("文件不存在".into()),
        },
        Err(e) => ModelStatusInfo {
            id: spec.id.clone(),
            state: ModelFileState::Corrupt,
            path: Some(p_str),
            detail: Some(e.to_string()),
        },
    }
}

/// 从本地文件导入模型到 models 目录：边拷边算 sha256，校验通过才改名落盘。
/// `progress(已拷贝字节, 总字节)`。
pub fn import_model(
    src: &Path,
    models_dir: &Path,
    spec: &ModelSpec,
    mut progress: impl FnMut(u64, u64),
) -> InferenceResult<PathBuf> {
    let dest = model_path(models_dir, spec)?;
    let expected_sha = spec
        .sha256
        .as_deref()
        .ok_or_else(|| InferenceError::ModelNotReady(spec.id.clone()))?;
    if !src.is_file() {
        return Err(InferenceError::ModelMissing(format!(
            "源文件不存在：{}",
            src.display()
        )));
    }
    if let (Ok(a), Ok(b)) = (fs::canonicalize(src), fs::canonicalize(&dest)) {
        if a == b {
            verify_model_file(&dest, spec)?;
            return Ok(dest);
        }
    }
    if let Some(parent) = dest.parent() {
        fs::create_dir_all(parent)?;
    }
    let part = part_path(&dest);
    let total = fs::metadata(src)?.len();
    if let Some(expected_size) = spec.size_bytes {
        if total != expected_size {
            return Err(InferenceError::Checksum(format!(
                "{} 大小不符：期望 {expected_size} 字节，导入文件 {total} 字节",
                spec.id
            )));
        }
    }

    let mut reader = File::open(src)?;
    let mut writer = File::create(&part)?;
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; 1 << 20];
    let mut done = 0u64;
    let result: InferenceResult<()> = (|| {
        loop {
            let n = reader.read(&mut buf)?;
            if n == 0 {
                break;
            }
            hasher.update(&buf[..n]);
            writer.write_all(&buf[..n])?;
            done += n as u64;
            progress(done, total);
        }
        writer.flush()?;
        Ok(())
    })();
    drop(writer);
    if let Err(e) = result {
        let _ = fs::remove_file(&part);
        return Err(e);
    }
    let actual = hex_lower(&hasher.finalize());
    if !actual.eq_ignore_ascii_case(expected_sha) {
        let _ = fs::remove_file(&part);
        return Err(InferenceError::Checksum(format!(
            "{} 的 sha256 不符：期望 {expected_sha}，实际 {actual}（已丢弃临时文件）",
            spec.id
        )));
    }
    commit_part(&part, &dest)?;
    Ok(dest)
}

/// 通过系统自带的 curl 下载模型（Win11 必带 `curl.exe`），完成后校验 sha256。
/// 下载地址来自 catalog 的 `download_url`；没有地址时只能 `import_model`。
pub fn download_model(
    models_dir: &Path,
    spec: &ModelSpec,
    mut progress: impl FnMut(u64, u64),
) -> InferenceResult<PathBuf> {
    let dest = model_path(models_dir, spec)?;
    let url = spec
        .download_url
        .as_deref()
        .filter(|u| !u.trim().is_empty())
        .ok_or_else(|| {
            InferenceError::Download(format!(
                "模型 {} 没有配置下载地址，请用本地导入（models import）",
                spec.id
            ))
        })?;
    if dest.is_file() && verify_model_file(&dest, spec).is_ok() {
        return Ok(dest);
    }
    if let Some(parent) = dest.parent() {
        fs::create_dir_all(parent)?;
    }
    let part = part_path(&dest);
    let _ = fs::remove_file(&part);
    let expected = spec.size_bytes.unwrap_or(0);

    let mut cmd = Command::new("curl");
    cmd.args([
        "-fL",
        "--retry",
        "3",
        "--retry-delay",
        "2",
        "--connect-timeout",
        "20",
        "-sS",
        "-o",
    ])
    .arg(&part)
    .arg(url)
    .stdout(Stdio::null())
    .stderr(Stdio::piped());
    let mut child = cmd
        .spawn()
        .map_err(|e| InferenceError::Download(format!("无法启动 curl（Win11 自带）：{e}")))?;

    // 轮询已下载字节数，推送进度
    loop {
        if let Ok(Some(status)) = child.try_wait() {
            if !status.success() {
                let mut err = String::new();
                if let Some(mut s) = child.stderr.take() {
                    let _ = s.read_to_string(&mut err);
                }
                let _ = fs::remove_file(&part);
                return Err(InferenceError::Download(format!(
                    "curl 退出码 {}：{}",
                    status.code().unwrap_or(-1),
                    err.trim()
                )));
            }
            break;
        }
        let now = fs::metadata(&part).map(|m| m.len()).unwrap_or(0);
        progress(now, expected);
        std::thread::sleep(Duration::from_millis(250));
    }

    // 校验 + 落盘
    let actual_size = fs::metadata(&part).map(|m| m.len()).unwrap_or(0);
    if expected > 0 && actual_size != expected {
        let _ = fs::remove_file(&part);
        return Err(InferenceError::Checksum(format!(
            "{} 下载大小不符：期望 {expected} 字节，实际 {actual_size} 字节",
            spec.id
        )));
    }
    let actual = sha256_file(&part)?;
    let expected_sha = spec.sha256.as_deref().unwrap_or_default();
    if !actual.eq_ignore_ascii_case(expected_sha) {
        let _ = fs::remove_file(&part);
        return Err(InferenceError::Checksum(format!(
            "{} 下载后 sha256 不符：期望 {expected_sha}，实际 {actual}（已丢弃）",
            spec.id
        )));
    }
    commit_part(&part, &dest)?;
    progress(actual_size, actual_size.max(1));
    Ok(dest)
}

fn part_path(dest: &Path) -> PathBuf {
    PathBuf::from(format!("{}.part", dest.display()))
}

fn commit_part(part: &Path, dest: &Path) -> InferenceResult<()> {
    if dest.exists() {
        // Windows 上 rename 不能覆盖已存在的文件
        fs::remove_file(dest)?;
    }
    fs::rename(part, dest)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use dxvideo_core::{ModelKind, ModelStatus};

    fn temp_dir(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("dxvideo-models-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }

    fn fake_spec(payload: &[u8]) -> ModelSpec {
        let mut hasher = Sha256::new();
        hasher.update(payload);
        ModelSpec {
            id: "fake".into(),
            kind: ModelKind::Upscale,
            name: "假模型".into(),
            orig_name: None,
            role: "测试".into(),
            status: ModelStatus::Verified,
            file: Some("sub/fake.onnx".into()),
            sha256: Some(hex_lower(&hasher.finalize())),
            size_bytes: Some(payload.len() as u64),
            scale: Some(4),
            tile: Some(64),
            tile_pad: Some(8),
            pad_multiple: None,
            fps_multiplier: None,
            source: None,
            license: None,
            download_url: None,
            notes: None,
            variants: Default::default(),
        }
    }

    #[test]
    fn import_verifies_and_installs() {
        let dir = temp_dir("import");
        let payload = b"hello onnx model bytes".repeat(1000);
        let src = dir.join("src.onnx");
        fs::write(&src, &payload).unwrap();
        let spec = fake_spec(&payload);
        let models = dir.join("models");
        let mut last = (0u64, 0u64);
        let dest = import_model(&src, &models, &spec, |a, b| last = (a, b)).unwrap();
        assert_eq!(dest, models.join("sub/fake.onnx"));
        assert_eq!(last, (payload.len() as u64, payload.len() as u64));
        assert!(verify_model_file(&dest, &spec).is_ok());
        assert!(ensure_model(&models, &spec).is_ok());
        // 已安装时再导入同一路径不报错
        assert!(ensure_model(&models, &spec).is_ok());
    }

    #[test]
    fn corrupt_source_is_rejected_and_leaves_no_file() {
        let dir = temp_dir("bad");
        let payload = b"a".repeat(4096);
        let src = dir.join("src.onnx");
        fs::write(&src, &payload).unwrap();
        let mut spec = fake_spec(&payload);
        spec.sha256 = Some("0".repeat(64));
        let models = dir.join("models");
        let err = import_model(&src, &models, &spec, |_, _| {}).unwrap_err();
        assert!(matches!(err, InferenceError::Checksum(_)));
        assert!(!models.join("sub/fake.onnx").exists());
        assert!(!part_path(&models.join("sub/fake.onnx")).exists());
    }

    #[test]
    fn corrupted_file_on_disk_is_detected() {
        let dir = temp_dir("corrupt");
        let payload = b"x".repeat(2048);
        let src = dir.join("src.onnx");
        fs::write(&src, &payload).unwrap();
        let spec = fake_spec(&payload);
        let models = dir.join("models");
        let dest = import_model(&src, &models, &spec, |_, _| {}).unwrap();
        let mut bytes = fs::read(&dest).unwrap();
        bytes[0] ^= 0xff;
        fs::write(&dest, bytes).unwrap();
        assert!(matches!(
            ensure_model(&models, &spec),
            Err(InferenceError::Checksum(_))
        ));
        let st = model_status(&models, &spec);
        assert_eq!(st.state, ModelFileState::Corrupt);
    }

    #[test]
    fn missing_and_pending_states() {
        let dir = temp_dir("missing");
        let payload = b"y".repeat(128);
        let spec = fake_spec(&payload);
        assert_eq!(
            model_status(&dir.join("models"), &spec).state,
            ModelFileState::Missing
        );
        let mut pending = spec.clone();
        pending.status = ModelStatus::Pending;
        assert_eq!(model_status(&dir, &pending).state, ModelFileState::NotReady);
        assert!(matches!(
            ensure_model(&dir, &pending),
            Err(InferenceError::ModelNotReady(_))
        ));
    }

    /// 真实走一遍 curl 下载 + sha256 校验 + 落盘（需要本机有 python 与 curl）。
    /// 默认忽略，手动跑：`cargo test -p dxvideo-inference download_local_http -- --ignored --nocapture`
    #[test]
    #[ignore = "需要 python 与 curl，手动运行"]
    fn download_local_http() {
        use std::net::TcpListener;
        use std::process::{Command, Stdio};
        use std::time::{Duration, Instant};

        let dir = temp_dir("http");
        let serve = dir.join("serve");
        fs::create_dir_all(&serve).unwrap();
        let payload: Vec<u8> = (0..200_000u32).map(|i| (i % 251) as u8).collect();
        let payload_path = dir.join("payload.bin");
        fs::write(&payload_path, &payload).unwrap();

        // 找一个空闲端口
        let port = {
            let l = TcpListener::bind("127.0.0.1:0").unwrap();
            l.local_addr().unwrap().port()
        };
        let mut server = Command::new("python")
            .args([
                "-m",
                "http.server",
                &port.to_string(),
                "--bind",
                "127.0.0.1",
                "--directory",
            ])
            .arg(&serve)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .expect("需要 python 启动本地 HTTP 服务");
        let deadline = Instant::now() + Duration::from_secs(5);
        while std::net::TcpStream::connect(("127.0.0.1", port)).is_err() {
            if Instant::now() > deadline {
                let _ = server.kill();
                panic!("本地 HTTP 服务未在 5 秒内就绪");
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        // 把 payload 放进服务目录，并用它的哈希构造 spec
        let served = serve.join("fake.onnx");
        fs::copy(&payload_path, &served).unwrap();
        let mut spec = fake_spec(&payload);
        spec.download_url = Some(format!("http://127.0.0.1:{port}/fake.onnx"));
        let models = dir.join("models");
        let mut last = (0u64, 0u64);
        let res = download_model(&models, &spec, |a, b| last = (a, b));
        let _ = server.kill();
        let _ = server.wait();
        let dest = res.unwrap();
        assert_eq!(dest, models.join("sub/fake.onnx"));
        assert_eq!(fs::read(&dest).unwrap(), payload);
        assert_eq!(last.0, payload.len() as u64);
        assert!(!part_path(&dest).exists());
    }

    #[test]
    fn download_without_url_is_a_clear_error() {
        let dir = temp_dir("nourl");
        let payload = b"z".repeat(10);
        let spec = fake_spec(&payload);
        let err = download_model(&dir, &spec, |_, _| {}).unwrap_err();
        assert!(matches!(err, InferenceError::Download(_)));
    }
}
