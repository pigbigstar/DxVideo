use std::path::{Path, PathBuf};

use ort::environment::Environment;
use ort::ep;
use ort::session::builder::GraphOptimizationLevel;
use ort::session::Session;
use ort::value::Tensor;

use crate::error::{classify_run_error, InferenceError, InferenceResult};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InterpOptions {
    /// 输入宽高必须对齐到该倍数（RIFE 4.26 为 64）。
    pub pad_multiple: usize,
    pub device_id: i32,
}

impl Default for InterpOptions {
    fn default() -> Self {
        Self {
            pad_multiple: 64,
            device_id: 0,
        }
    }
}

/// 低分辨率采样的平均绝对差（0..255）。用于切镜检测：跨镜头不插帧。
///
/// 采样步长 4 像素；只比较每 4 像素一个样本，速度与分辨率线性相关但很快
/// （720p 单帧约 0.3ms），P0 实测能区分镜头硬切与普通运动。
pub fn scene_mad(a: &[u8], b: &[u8], w: usize, h: usize) -> f32 {
    let step = 4usize;
    let mut sum = 0u64;
    let mut cnt = 0u64;
    let mut y = 0;
    while y < h {
        let mut x = 0;
        while x < w {
            let i = (y * w + x) * 3;
            for c in 0..3 {
                let d = (a[i + c] as i32 - b[i + c] as i32).unsigned_abs();
                sum += d as u64;
            }
            cnt += 3;
            x += step;
        }
        y += step;
    }
    if cnt == 0 {
        0.0
    } else {
        sum as f32 / cnt as f32
    }
}

pub struct InterpEngine {
    model_path: PathBuf,
    device_id: i32,
    session: Session,
    pad_multiple: usize,
}

impl InterpEngine {
    pub fn new(
        runtime: &crate::Runtime,
        model_path: &Path,
        opts: InterpOptions,
    ) -> InferenceResult<Self> {
        if opts.pad_multiple == 0 {
            return Err(InferenceError::InvalidInput("pad_multiple 不能为 0".into()));
        }
        if !model_path.is_file() {
            return Err(InferenceError::ModelMissing(
                model_path.display().to_string(),
            ));
        }
        let session = make_session(runtime.env(), model_path, opts.device_id)?;
        Ok(Self {
            model_path: model_path.to_path_buf(),
            device_id: opts.device_id,
            session,
            pad_multiple: opts.pad_multiple,
        })
    }

    pub fn pad_multiple(&self) -> usize {
        self.pad_multiple
    }

    /// 在 a、b 两帧之间按 `timestep` 插一帧（0.5 = 正中间）。输入输出均为 `rgb24` 同尺寸。
    pub fn interp(
        &mut self,
        a: &[u8],
        b: &[u8],
        w: usize,
        h: usize,
        timestep: f32,
    ) -> InferenceResult<Vec<u8>> {
        let expect = w * h * 3;
        if w == 0
            || h == 0
            || a.len() != expect
            || b.len() != expect
            || !(timestep > 0.0 && timestep < 1.0)
        {
            return Err(InferenceError::InvalidInput(format!(
                "插帧参数不合法：{w}x{h}，a={} B，b={} B，t={timestep}",
                a.len(),
                b.len()
            )));
        }
        let m = self.pad_multiple;
        let (pw, ph) = (w.div_ceil(m) * m, h.div_ceil(m) * m);
        let n = pw * ph;
        let mut ta = vec![0f32; 3 * n];
        let mut tb = vec![0f32; 3 * n];
        for c in 0..3 {
            let pa = &mut ta[c * n..(c + 1) * n];
            let pb = &mut tb[c * n..(c + 1) * n];
            for y in 0..ph {
                let yy = y.min(h - 1);
                for x in 0..pw {
                    let xx = x.min(w - 1);
                    let si = (yy * w + xx) * 3 + c;
                    pa[y * pw + x] = a[si] as f32 / 255.0;
                    pb[y * pw + x] = b[si] as f32 / 255.0;
                }
            }
        }
        let t_a = Tensor::from_array(([1usize, 3, ph, pw], ta))
            .map_err(|e| InferenceError::Run(e.to_string()))?;
        let t_b = Tensor::from_array(([1usize, 3, ph, pw], tb))
            .map_err(|e| InferenceError::Run(e.to_string()))?;
        let t_t = Tensor::from_array(([1usize, 1, 1, 1], vec![timestep]))
            .map_err(|e| InferenceError::Run(e.to_string()))?;
        let outputs = self
            .session
            .run(ort::inputs!["img0" => t_a, "img1" => t_b, "timestep" => t_t])
            .map_err(|e| classify_run_error(format!("补帧推理失败：{e}")))?;
        let (shape, data) = outputs[0]
            .try_extract_tensor::<f32>()
            .map_err(|e| InferenceError::Run(format!("读取输出失败：{e}")))?;
        let (oh, ow) = (shape[2] as usize, shape[3] as usize);
        if ow < w || oh < h {
            return Err(InferenceError::Run(format!(
                "补帧输出尺寸 {ow}x{oh} 小于输入 {w}x{h}"
            )));
        }
        let mut rgb = vec![0u8; expect];
        for c in 0..3 {
            let plane = c * ow * oh;
            for y in 0..h {
                let row = plane + y * ow;
                // 最内层按像素写；按通道循环避免 3 次除法
                for x in 0..w {
                    let v = data[row + x].clamp(0.0, 1.0);
                    rgb[(y * w + x) * 3 + c] = (v * 255.0 + 0.5) as u8;
                }
            }
        }
        Ok(rgb)
    }

    /// 显存不足后重建会话（worker 在 OOM 时调用）。
    #[allow(dead_code)]
    pub(crate) fn rebuild(&mut self, env: &Environment) -> InferenceResult<()> {
        self.session = make_session(env, &self.model_path, self.device_id)?;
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scene_mad_is_zero_for_identical_frames() {
        let f = vec![120u8; 64 * 48 * 3];
        assert_eq!(scene_mad(&f, &f, 64, 48), 0.0);
    }

    #[test]
    fn scene_mad_is_high_for_unrelated_frames() {
        let a = vec![0u8; 64 * 48 * 3];
        let b = vec![255u8; 64 * 48 * 3];
        assert!((scene_mad(&a, &b, 64, 48) - 255.0).abs() < 0.01);
    }
}
