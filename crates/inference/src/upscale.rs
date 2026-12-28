use std::path::{Path, PathBuf};

use ort::environment::Environment;
use ort::ep;
use ort::session::builder::GraphOptimizationLevel;
use ort::session::Session;
use ort::value::Tensor;

use crate::error::{classify_run_error, InferenceError, InferenceResult};

/// 分块参数。`tile` 是模型输入边长（像素），`pad` 是相邻块重叠的边长。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UpscaleOptions {
    pub tile: usize,
    pub tile_pad: usize,
    /// 模型原生放大倍率（如 4）。
    pub scale: usize,
    pub device_id: i32,
    /// 显存不足时允许把 tile 减半重试的最小边长。
    pub min_tile: usize,
}

impl UpscaleOptions {
    pub fn new(tile: u32, tile_pad: u32, scale: u32, device_id: i32) -> Self {
        Self {
            tile: tile as usize,
            tile_pad: tile_pad as usize,
            scale: scale as usize,
            device_id,
            min_tile: 128,
        }
    }

    pub(crate) fn validate(&self) -> InferenceResult<()> {
        if self.scale == 0 || self.scale > 8 {
            return Err(InferenceError::InvalidInput(format!(
                "不支持的放大倍率：{}",
                self.scale
            )));
        }
        if self.tile < 32 || self.tile % 16 != 0 {
            return Err(InferenceError::InvalidInput(format!(
                "tile 必须是 16 的倍数且不小于 32，当前 {}",
                self.tile
            )));
        }
        if self.tile_pad * 2 >= self.tile {
            return Err(InferenceError::InvalidInput(format!(
                "tile_pad {} 过大（tile {}），重叠区会吃掉整块",
                self.tile_pad, self.tile
            )));
        }
        Ok(())
    }
}

fn make_session(env: &Environment, model: &Path, device_id: i32) -> InferenceResult<Session> {
    let dml = ep::DirectML::default().with_device_id(device_id).build();
    Session::builder(env)
        .map_err(|e| InferenceError::ModelLoad(e.to_string()))?
        .with_execution_providers([dml])
        .map_err(|e| InferenceError::ModelLoad(format!("DirectML 初始化失败：{e}")))?
        .with_optimization_level(GraphOptimizationLevel::Level3)
        .map_err(|e| InferenceError::ModelLoad(e.to_string()))?
        .commit_from_file(model)
        .map_err(|e| InferenceError::ModelLoad(format!("{}：{e}", model.display())))
}

/// 给定维度和 tile 边长，算出覆盖整个维度的所有 tile 起点（最后一块贴住边缘）。
pub fn tile_starts(dim: usize, tile: usize, step: usize) -> Vec<usize> {
    if dim <= tile {
        return vec![0];
    }
    let mut v = Vec::new();
    let mut s = 0usize;
    while s + tile < dim {
        v.push(s);
        s += step;
    }
    v.push(dim - tile);
    v
}

pub struct UpscaleEngine {
    env: Environment,
    model_path: PathBuf,
    device_id: i32,
    session: Session,
    tile: usize,
    base_tile: usize,
    pad: usize,
    scale: usize,
    /// 复用的输入缓冲：3 × tile × tile（CHW，0..1）。
    tile_in: Vec<f32>,
    /// 已因显存不足降档的次数，供日志/界面提示。
    pub downgrades: u32,
}

impl UpscaleEngine {
    pub fn new(
        runtime: &crate::Runtime,
        model_path: &Path,
        opts: UpscaleOptions,
    ) -> InferenceResult<Self> {
        opts.validate()?;
        if !model_path.is_file() {
            return Err(InferenceError::ModelMissing(
                model_path.display().to_string(),
            ));
        }
        let session = make_session(runtime.env(), model_path, opts.device_id)?;
        Ok(Self {
            env: runtime.env().clone(),
            model_path: model_path.to_path_buf(),
            device_id: opts.device_id,
            session,
            tile: opts.tile,
            base_tile: opts.tile,
            pad: opts.tile_pad,
            scale: opts.scale,
            tile_in: vec![0.0; 3 * opts.tile * opts.tile],
            downgrades: 0,
        })
    }

    pub fn tile(&self) -> usize {
        self.tile
    }

    pub fn base_tile(&self) -> usize {
        self.base_tile
    }

    pub fn scale(&self) -> usize {
        self.scale
    }

    /// 超分一帧。输入 `rgb24`，返回 `scale` 倍尺寸的 `rgb24`。
    ///
    /// 显存不足时自动把 tile 减半（最多两次，最低到 `min_tile`）并重建会话重试。
    pub fn upscale(&mut self, rgb: &[u8], w: usize, h: usize) -> InferenceResult<Vec<u8>> {
        if w == 0 || h == 0 || rgb.len() != w * h * 3 {
            return Err(InferenceError::InvalidInput(format!(
                "帧尺寸不匹配：{w}x{h} 需要 {} 字节，实际 {}",
                w * h * 3,
                rgb.len()
            )));
        }
        let mut last_err = None;
        // 1 次正常 + 最多 2 次降档
        for _ in 0..3 {
            match self.upscale_once(rgb, w, h) {
                Ok(out) => return Ok(out),
                Err(InferenceError::OutOfMemory(msg)) => {
                    let next = self.tile / 2;
                    if next < 128 || self.tile <= 128 {
                        last_err = Some(InferenceError::OutOfMemory(msg));
                        break;
                    }
                    log_eprintln(&format!(
                        "[inference] 显存不足，tile {} -> {} 后重试（{msg}）",
                        self.tile, next
                    ));
                    self.tile = next;
                    self.downgrades += 1;
                    self.tile_in = vec![0.0; 3 * self.tile * self.tile];
                    // 重建会话，清掉可能已损坏的 DirectML 资源
                    self.session = make_session(&self.env, &self.model_path, self.device_id)?;
                }
                Err(e) => return Err(e),
            }
        }
        Err(last_err.unwrap_or_else(|| InferenceError::Run("超分失败".into())))
    }

    fn upscale_once(&mut self, rgb: &[u8], w: usize, h: usize) -> InferenceResult<Vec<u8>> {
        let (tile, pad, scale) = (self.tile, self.pad, self.scale);
        let (ow, oh) = (w * scale, h * scale);
        let mut dst = vec![0u8; ow * oh * 3];
        let step = tile.saturating_sub(2 * pad).max(1);
        let xs = tile_starts(w, tile, step);
        let ys = tile_starts(h, tile, step);
        let ts = tile * scale;

        for &sy in &ys {
            for &sx in &xs {
                {
                    let buf = &mut self.tile_in;
                    for c in 0..3 {
                        let plane = &mut buf[c * tile * tile..(c + 1) * tile * tile];
                        for ty in 0..tile {
                            let py = (sy + ty).min(h - 1);
                            let row = &rgb[(py * w) * 3..(py * w + w) * 3];
                            for tx in 0..tile {
                                let px = (sx + tx).min(w - 1);
                                plane[ty * tile + tx] = row[px * 3 + c] as f32 / 255.0;
                            }
                        }
                    }
                }
                let tensor = Tensor::from_array(([1usize, 3, tile, tile], self.tile_in.clone()))
                    .map_err(|e| InferenceError::Run(e.to_string()))?;
                let outputs = self
                    .session
                    .run(ort::inputs![tensor])
                    .map_err(|e| classify_run_error(format!("超分推理失败：{e}")))?;
                let (shape, data) = outputs[0]
                    .try_extract_tensor::<f32>()
                    .map_err(|e| InferenceError::Run(format!("读取输出失败：{e}")))?;
                let ohs = shape[2] as usize;
                let ows = shape[3] as usize;
                if ohs != ts || ows != ts {
                    return Err(InferenceError::Run(format!(
                        "输出块尺寸 {ows}x{ohs} 与期望 {ts}x{ts} 不符（模型倍率与配置不一致？）"
                    )));
                }
                for ty in 0..ts {
                    let dy = sy * scale + ty;
                    if dy >= oh {
                        break;
                    }
                    for tx in 0..ts {
                        let dx = sx * scale + tx;
                        if dx >= ow {
                            break;
                        }
                        let di = (dy * ow + dx) * 3;
                        let si = ty * ts + tx;
                        for c in 0..3 {
                            let v = data[c * ts * ts + si].clamp(0.0, 1.0);
                            dst[di + c] = (v * 255.0 + 0.5) as u8;
                        }
                    }
                }
            }
        }
        Ok(dst)
    }
}

fn log_eprintln(s: &str) {
    eprintln!("{s}");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tile_starts_cover_edges_without_gaps() {
        // 1080p 宽度、tile 512、pad 16 → step 480
        let v = tile_starts(1280, 512, 480);
        assert_eq!(v.first(), Some(&0));
        assert_eq!(v.last(), Some(&(1280 - 512)));
        for pair in v.windows(2) {
            assert!(pair[1] - pair[0] <= 480);
        }
        assert_eq!(tile_starts(300, 512, 480), vec![0]);
    }

    #[test]
    fn odd_sizes_still_covered() {
        for dim in [1usize, 63, 511, 512, 513, 720, 1080, 2160] {
            let v = tile_starts(dim, 512, 480);
            assert_eq!(v[0], 0);
            let last = *v.last().unwrap();
            assert!(last + 512 >= dim);
            assert!(last < dim);
        }
    }

    #[test]
    fn options_are_validated() {
        assert!(UpscaleOptions::new(512, 16, 4, 0).validate().is_ok());
        assert!(UpscaleOptions::new(64, 32, 4, 0).validate().is_err());
        assert!(UpscaleOptions::new(512, 16, 0, 0).validate().is_err());
        assert!(UpscaleOptions::new(500, 16, 4, 0).validate().is_err());
    }
}
