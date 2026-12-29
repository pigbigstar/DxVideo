use std::path::{Path, PathBuf};

use ort::environment::Environment;
use ort::memory::{AllocationDevice, Allocator, AllocatorType, MemoryInfo, MemoryType};
use ort::session::{IoBinding, Session};
use ort::value::{Tensor, TensorElementType, ValueType};

use crate::error::{classify_run_error, InferenceError, InferenceResult};
use crate::upscale::{create_binding, open_session, probe_model_inputs, spatial_overrides};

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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum OutKind {
    /// 新版模型：输出 NHWC uint8（量化融合在 ONNX 尾部），图捕获 + IoBinding。
    U8Nhwc,
    /// 旧模型：输出 NCHW float32。
    F32Chw,
}

/// 新版模型的一次会话（绑定尺寸 pw×ph，带图捕获）。
struct Inner {
    session: Session,
    binding: Option<IoBinding>,
    capture: bool,
    fallback_used: bool,
    img0: Option<Tensor<f32>>,
    img1: Option<Tensor<f32>>,
    timestep: Option<Tensor<f32>>,
    pw: usize,
    ph: usize,
}

pub struct InterpEngine {
    env: Environment,
    model_path: PathBuf,
    device_id: i32,
    pad_multiple: usize,
    kind: OutKind,
    names: [String; 3],
    output_name: String,
    img_ty: ValueType,
    /// 旧模型路径常驻会话。
    legacy_session: Option<Session>,
    inner: Option<Inner>,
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
        let env = runtime.env().clone();
        let (inputs, outputs) = probe_model_inputs(&env, model_path)?;
        if inputs.len() < 3 {
            return Err(InferenceError::ModelLoad(format!(
                "补帧模型需要 3 个输入（img0/img1/timestep），实际 {} 个",
                inputs.len()
            )));
        }
        let (out_name, out_ty) = outputs
            .first()
            .cloned()
            .ok_or_else(|| InferenceError::ModelLoad("补帧模型没有输出".into()))?;
        let kind = match out_ty.tensor_type() {
            Some(TensorElementType::Uint8) => OutKind::U8Nhwc,
            Some(TensorElementType::Float32) => OutKind::F32Chw,
            other => {
                return Err(InferenceError::ModelLoad(format!(
                    "补帧模型输出类型不受支持（{other:?}）"
                )))
            }
        };
        if inputs[0].1.tensor_type() != Some(TensorElementType::Float32) {
            return Err(InferenceError::ModelLoad(
                "补帧模型输入不是 float32，不受支持".into(),
            ));
        }
        let names = [
            inputs[0].0.clone(),
            inputs[1].0.clone(),
            inputs[2].0.clone(),
        ];
        let img_ty = inputs[0].1.clone();
        let legacy_session = if kind == OutKind::F32Chw {
            Some(open_session(&env, model_path, opts.device_id, &[], false)?)
        } else {
            None
        };
        Ok(Self {
            env,
            model_path: model_path.to_path_buf(),
            device_id: opts.device_id,
            pad_multiple: opts.pad_multiple,
            kind,
            names,
            output_name: out_name,
            img_ty,
            legacy_session,
            inner: None,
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
        match self.kind {
            OutKind::U8Nhwc => self.interp_u8(a, b, w, h, pw, ph, timestep),
            OutKind::F32Chw => self.interp_legacy(a, b, w, h, pw, ph, timestep),
        }
    }

    fn ensure_inner(&mut self, pw: usize, ph: usize, allow_capture: bool) -> InferenceResult<()> {
        if matches!(&self.inner, Some(inner) if inner.pw == pw && inner.ph == ph) {
            return Ok(());
        }
        self.inner = None; // 先释放旧会话/绑定再建新的
        let overrides = spatial_overrides(&self.img_ty, ph as i64, pw as i64);
        let mut capture = allow_capture;
        let (session, binding) = loop {
            match open_session(
                &self.env,
                &self.model_path,
                self.device_id,
                &overrides,
                capture,
            ) {
                Ok(s) => {
                    if capture {
                        match create_binding(&s, &self.output_name) {
                            Ok(b) => break (s, Some(b)),
                            Err(e) => {
                                log_eprintln(&format!(
                                    "[inference] 补帧输出绑定失败，退回普通推理：{e}"
                                ));
                                capture = false;
                                continue;
                            }
                        }
                    }
                    break (s, None);
                }
                Err(e) if capture => {
                    log_eprintln(&format!("[inference] 补帧图捕获不可用，退回普通推理：{e}"));
                    capture = false;
                }
                Err(e) => return Err(e),
            }
        };
        let (img0, img1, timestep) = if binding.is_some() {
            let shape = [1usize, 3, ph, pw];
            let a = Tensor::<f32>::new(&Allocator::default(), shape)
                .map_err(|e| InferenceError::Run(format!("分配补帧输入张量失败：{e}")))?;
            let b = Tensor::<f32>::new(&Allocator::default(), shape)
                .map_err(|e| InferenceError::Run(format!("分配补帧输入张量失败：{e}")))?;
            let t = Tensor::<f32>::new(&Allocator::default(), [1usize, 1, 1, 1])
                .map_err(|e| InferenceError::Run(format!("分配时间步张量失败：{e}")))?;
            (Some(a), Some(b), Some(t))
        } else {
            (None, None, None)
        };
        self.inner = Some(Inner {
            session,
            binding,
            capture,
            fallback_used: false,
            img0,
            img1,
            timestep,
            pw,
            ph,
        });
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    fn interp_u8(
        &mut self,
        a: &[u8],
        b: &[u8],
        w: usize,
        h: usize,
        pw: usize,
        ph: usize,
        timestep: f32,
    ) -> InferenceResult<Vec<u8>> {
        self.ensure_inner(pw, ph, true)?;
        let result = {
            let inner = self.inner.as_mut().expect("ensure_inner 已建");
            if inner.binding.is_some() {
                run_bound(inner, &self.names, a, b, w, h, pw, ph, timestep)
            } else {
                run_plain_u8(inner, &self.names, a, b, w, h, pw, ph, timestep)
            }
        };
        match result {
            Ok(out) => Ok(out),
            Err(e) => {
                // 图捕获在个别驱动上可能到运行期才失败：退回普通会话重试一次
                let can_fallback = self
                    .inner
                    .as_ref()
                    .is_some_and(|i| i.capture && !i.fallback_used && !e.is_oom());
                if !can_fallback {
                    return Err(e);
                }
                log_eprintln(&format!(
                    "[inference] 补帧图捕获执行失败，退回普通推理：{e}"
                ));
                self.inner = None;
                self.ensure_inner(pw, ph, false)?;
                let inner = self.inner.as_mut().expect("已重建普通会话");
                inner.fallback_used = true;
                run_plain_u8(inner, &self.names, a, b, w, h, pw, ph, timestep)
            }
        }
    }

    /// 旧模型（NCHW float32 输出）路径：保持原有行为。
    #[allow(clippy::too_many_arguments)]
    fn interp_legacy(
        &mut self,
        a: &[u8],
        b: &[u8],
        w: usize,
        h: usize,
        pw: usize,
        ph: usize,
        timestep: f32,
    ) -> InferenceResult<Vec<u8>> {
        let n = pw * ph;
        let mut ta = vec![0f32; 3 * n];
        let mut tb = vec![0f32; 3 * n];
        pack_planes(&mut ta, a, w, h, pw, ph);
        pack_planes(&mut tb, b, w, h, pw, ph);
        let t_a = Tensor::from_array(([1usize, 3, ph, pw], ta))
            .map_err(|e| InferenceError::Run(e.to_string()))?;
        let t_b = Tensor::from_array(([1usize, 3, ph, pw], tb))
            .map_err(|e| InferenceError::Run(e.to_string()))?;
        let t_t = Tensor::from_array(([1usize, 1, 1, 1], vec![timestep]))
            .map_err(|e| InferenceError::Run(e.to_string()))?;
        let session = self.legacy_session.as_mut().expect("旧模型会话已建");
        let outputs = session
            .run(ort::inputs![
                self.names[0].as_str() => t_a,
                self.names[1].as_str() => t_b,
                self.names[2].as_str() => t_t
            ])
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
        let mut rgb = vec![0u8; w * h * 3];
        for c in 0..3 {
            let plane = c * ow * oh;
            for y in 0..h {
                let row = plane + y * ow;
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
        self.legacy_session = if self.kind == OutKind::F32Chw {
            Some(open_session(
                env,
                &self.model_path,
                self.device_id,
                &[],
                false,
            )?)
        } else {
            None
        };
        self.inner = None;
        Ok(())
    }
}

/// 把 rgb24 按边缘复制 padding 打包成 3×(ph×pw) 的 CHW float（0..1）。
fn pack_planes(dst: &mut [f32], rgb: &[u8], w: usize, h: usize, pw: usize, ph: usize) {
    const INV: f32 = 1.0 / 255.0;
    let n = pw * ph;
    let (r, rest) = dst.split_at_mut(n);
    let (g, b) = rest.split_at_mut(n);
    let full = pw == w;
    for y in 0..ph {
        let yy = y.min(h - 1);
        let row = &rgb[yy * w * 3..yy * w * 3 + w * 3];
        let off = y * pw;
        let (r_row, g_row, b_row) = (
            &mut r[off..off + pw],
            &mut g[off..off + pw],
            &mut b[off..off + pw],
        );
        if full {
            for x in 0..w {
                let p = x * 3;
                r_row[x] = row[p] as f32 * INV;
                g_row[x] = row[p + 1] as f32 * INV;
                b_row[x] = row[p + 2] as f32 * INV;
            }
        } else {
            for x in 0..pw {
                let px = x.min(w - 1);
                let p = px * 3;
                r_row[x] = row[p] as f32 * INV;
                g_row[x] = row[p + 1] as f32 * INV;
                b_row[x] = row[p + 2] as f32 * INV;
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn run_bound(
    inner: &mut Inner,
    names: &[String; 3],
    a: &[u8],
    b: &[u8],
    w: usize,
    h: usize,
    pw: usize,
    ph: usize,
    timestep: f32,
) -> InferenceResult<Vec<u8>> {
    let Inner {
        session,
        binding,
        img0,
        img1,
        timestep: tt,
        ..
    } = inner;
    let binding = binding.as_mut().expect("binding 存在");
    let img0 = img0.as_mut().expect("img0 存在");
    let img1 = img1.as_mut().expect("img1 存在");
    let tt = tt.as_mut().expect("timestep 存在");
    {
        let (_, d0) = img0.extract_tensor_mut();
        pack_planes(d0, a, w, h, pw, ph);
        let (_, d1) = img1.extract_tensor_mut();
        pack_planes(d1, b, w, h, pw, ph);
        let (_, dt) = tt.extract_tensor_mut();
        dt[0] = timestep;
    }
    binding
        .bind_input(names[0].as_str(), &*img0)
        .map_err(|e| classify_run_error(format!("补帧输入绑定失败：{e}")))?;
    binding
        .bind_input(names[1].as_str(), &*img1)
        .map_err(|e| classify_run_error(format!("补帧输入绑定失败：{e}")))?;
    binding
        .bind_input(names[2].as_str(), &*tt)
        .map_err(|e| classify_run_error(format!("补帧输入绑定失败：{e}")))?;
    let outputs = session
        .run_binding(binding)
        .map_err(|e| classify_run_error(format!("补帧推理失败：{e}")))?;
    let (shape, data) = outputs[0]
        .try_extract_tensor::<u8>()
        .map_err(|e| InferenceError::Run(format!("读取输出失败：{e}")))?;
    crop_nhwc_u8(shape, data, w, h, pw, ph)
}

#[allow(clippy::too_many_arguments)]
fn run_plain_u8(
    inner: &mut Inner,
    names: &[String; 3],
    a: &[u8],
    b: &[u8],
    w: usize,
    h: usize,
    pw: usize,
    ph: usize,
    timestep: f32,
) -> InferenceResult<Vec<u8>> {
    let n = pw * ph;
    let mut ta = vec![0f32; 3 * n];
    let mut tb = vec![0f32; 3 * n];
    pack_planes(&mut ta, a, w, h, pw, ph);
    pack_planes(&mut tb, b, w, h, pw, ph);
    let t_a = Tensor::from_array(([1usize, 3, ph, pw], ta))
        .map_err(|e| InferenceError::Run(e.to_string()))?;
    let t_b = Tensor::from_array(([1usize, 3, ph, pw], tb))
        .map_err(|e| InferenceError::Run(e.to_string()))?;
    let t_t = Tensor::from_array(([1usize, 1, 1, 1], vec![timestep]))
        .map_err(|e| InferenceError::Run(e.to_string()))?;
    let outputs = inner
        .session
        .run(ort::inputs![
            names[0].as_str() => t_a,
            names[1].as_str() => t_b,
            names[2].as_str() => t_t
        ])
        .map_err(|e| classify_run_error(format!("补帧推理失败：{e}")))?;
    let (shape, data) = outputs[0]
        .try_extract_tensor::<u8>()
        .map_err(|e| InferenceError::Run(format!("读取输出失败：{e}")))?;
    crop_nhwc_u8(shape, data, w, h, pw, ph)
}

/// 把 NHWC u8 输出（ph×pw×3）裁成 w×h 的 rgb24。
fn crop_nhwc_u8(
    shape: &[i64],
    data: &[u8],
    w: usize,
    h: usize,
    pw: usize,
    ph: usize,
) -> InferenceResult<Vec<u8>> {
    let ok = shape.len() == 4
        && shape[0] == 1
        && shape[1] as usize == ph
        && shape[2] as usize == pw
        && shape[3] == 3;
    if !ok {
        return Err(InferenceError::Run(format!(
            "补帧输出形状 {shape:?} 与期望 [1,{ph},{pw},3] 不符"
        )));
    }
    if pw == w {
        return Ok(data[..w * h * 3].to_vec());
    }
    let mut rgb = vec![0u8; w * h * 3];
    let row_bytes = w * 3;
    for y in 0..h {
        let si = y * pw * 3;
        let di = y * row_bytes;
        rgb[di..di + row_bytes].copy_from_slice(&data[si..si + row_bytes]);
    }
    Ok(rgb)
}

fn log_eprintln(s: &str) {
    eprintln!("{s}");
}

/// 保留给未来直接构造 MemoryInfo 的调用点（与 upscale 的绑定路径保持一致）。
#[allow(dead_code)]
fn cpu_output_mem() -> InferenceResult<MemoryInfo<'static>> {
    MemoryInfo::new(
        AllocationDevice::CPU,
        0,
        AllocatorType::Device,
        MemoryType::CPUOutput,
    )
    .map_err(|e| InferenceError::Run(format!("创建输出内存信息失败：{e}")))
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

    #[test]
    fn pack_planes_matches_legacy_layout_with_padding() {
        let (w, h, pw, ph) = (5usize, 3usize, 8usize, 4usize);
        let rgb: Vec<u8> = (0..w * h * 3).map(|i| (i * 11 % 256) as u8).collect();
        let mut out = vec![0f32; 3 * pw * ph];
        pack_planes(&mut out, &rgb, w, h, pw, ph);
        // 右下角越界像素贴住 (w-1, h-1)
        let si = ((h - 1) * w + (w - 1)) * 3;
        let n = pw * ph;
        for c in 0..3 {
            assert!(
                (out[c * n + (ph - 1) * pw + (pw - 1)] - rgb[si + c] as f32 / 255.0).abs() < 1e-6
            );
        }
    }
}
