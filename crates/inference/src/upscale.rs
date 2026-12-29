use std::path::{Path, PathBuf};

use ort::environment::Environment;
use ort::ep;
use ort::memory::{AllocationDevice, Allocator, AllocatorType, MemoryInfo, MemoryType};
use ort::session::builder::GraphOptimizationLevel;
use ort::session::{IoBinding, Session};
use ort::value::{Tensor, TensorElementType, ValueType};

use crate::error::{classify_run_error, InferenceError, InferenceResult};

/// 分块参数。`tile` 是模型输入边长（像素），`pad` 是相邻块重叠的边长。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UpscaleOptions {
    pub tile: usize,
    pub tile_pad: usize,
    /// 模型文件的输出倍率（如 4；内置降采样变体为 2）。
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

/// 模型输出的布局。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum OutMode {
    /// 新版模型：NHWC uint8（量化已融合进 ONNX 尾部），走 IoBinding + DirectML 图捕获。
    U8Nhwc,
    /// 旧模型 / 用户导入模型：NCHW float32（逐块转 u8）。
    F32Chw,
}

/// 模型输入输出元数据（来自一次轻量探查会话）。
struct ModelIo {
    input_name: String,
    input_ty: ValueType,
    output_name: String,
    output_ty: ValueType,
}

/// 一组 (输入/输出名字, 类型)。
pub(crate) type NamedTypes = Vec<(String, ValueType)>;

/// 用 CPU 默认 EP、关优化建一个临时会话，仅读取各输入输出的 (名字, 类型)；读完即释放。
pub(crate) fn probe_model_inputs(
    env: &Environment,
    model: &Path,
) -> InferenceResult<(NamedTypes, NamedTypes)> {
    let session = Session::builder(env)
        .map_err(|e| InferenceError::ModelLoad(e.to_string()))?
        .with_optimization_level(GraphOptimizationLevel::Disable)
        .map_err(|e| InferenceError::ModelLoad(e.to_string()))?
        .commit_from_file(model)
        .map_err(|e| InferenceError::ModelLoad(format!("{}：{e}", model.display())))?;
    let inputs: Vec<(String, ValueType)> = session
        .inputs()
        .iter()
        .map(|i| (i.name().to_string(), i.dtype().clone()))
        .collect();
    let outputs: Vec<(String, ValueType)> = session
        .outputs()
        .iter()
        .map(|o| (o.name().to_string(), o.dtype().clone()))
        .collect();
    Ok((inputs, outputs))
}

fn probe_model_io(env: &Environment, model: &Path) -> InferenceResult<ModelIo> {
    let (inputs, outputs) = probe_model_inputs(env, model)?;
    let (input_name, input_ty) = inputs
        .into_iter()
        .next()
        .ok_or_else(|| InferenceError::ModelLoad("模型没有输入".into()))?;
    let (output_name, output_ty) = outputs
        .into_iter()
        .next()
        .ok_or_else(|| InferenceError::ModelLoad("模型没有输出".into()))?;
    Ok(ModelIo {
        input_name,
        input_ty,
        output_name,
        output_ty,
    })
}

/// 按 NCHW 布局把输入张量的符号维度（n/h/w）固定为具体数值，供图捕获使用。
/// 返回去重后的 (维度符号名, 数值) 列表。
pub(crate) fn spatial_overrides(ty: &ValueType, h: i64, w: i64) -> Vec<(String, i64)> {
    let ValueType::Tensor {
        shape,
        dimension_symbols,
        ..
    } = ty
    else {
        return Vec::new();
    };
    let mut out: Vec<(String, i64)> = Vec::new();
    for (pos, target) in [(0usize, 1i64), (2usize, h), (3usize, w)] {
        let Some(&dim) = shape.get(pos) else {
            continue;
        };
        if dim >= 0 {
            continue;
        }
        let Some(name) = dimension_symbols.get(pos) else {
            continue;
        };
        if name.is_empty() {
            continue;
        }
        if out.iter().any(|(n, _)| n == name) {
            continue;
        }
        out.push((name.clone(), target));
    }
    out
}

pub(crate) fn open_session(
    env: &Environment,
    model: &Path,
    device_id: i32,
    overrides: &[(String, i64)],
    capture: bool,
) -> InferenceResult<Session> {
    let mut builder = Session::builder(env)
        .map_err(|e| InferenceError::ModelLoad(e.to_string()))?
        .with_optimization_level(GraphOptimizationLevel::Level3)
        .map_err(|e| InferenceError::ModelLoad(e.to_string()))?;
    // 注意：配置项与维度覆盖必须在注册 DirectML EP 之前写入——
    // `with_execution_providers` 会立刻创建 DML EP，它在创建时读取 `ep.dml.enable_graph_capture`，
    // 之后再写这项就不会生效（不报错但图捕获保持关闭）。
    if capture {
        builder = builder
            .with_config_entry("ep.dml.enable_graph_capture", "1")
            .map_err(|e| InferenceError::ModelLoad(format!("DirectML 图捕获配置失败：{e}")))?;
    }
    for (name, value) in overrides {
        builder = builder.with_dimension_override(name, *value).map_err(|e| {
            InferenceError::ModelLoad(format!("固定输入维度 {name}={value} 失败：{e}"))
        })?;
    }
    let dml = ep::DirectML::default().with_device_id(device_id).build();
    builder = builder
        .with_execution_providers([dml])
        .map_err(|e| InferenceError::ModelLoad(format!("DirectML 初始化失败：{e}")))?;
    builder
        .commit_from_file(model)
        .map_err(|e| InferenceError::ModelLoad(format!("{}：{e}", model.display())))
}

pub(crate) fn create_binding(session: &Session, output_name: &str) -> InferenceResult<IoBinding> {
    let mut binding = session
        .create_binding()
        .map_err(|e| InferenceError::Run(format!("创建 IoBinding 失败：{e}")))?;
    let out_mem = MemoryInfo::new(
        AllocationDevice::CPU,
        0,
        AllocatorType::Device,
        MemoryType::CPUOutput,
    )
    .map_err(|e| InferenceError::Run(format!("创建输出内存信息失败：{e}")))?;
    binding
        .bind_output_to_device(output_name, &out_mem)
        .map_err(|e| InferenceError::Run(format!("绑定模型输出失败：{e}")))?;
    Ok(binding)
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

/// 把 rgb24 里以 (sx,sy) 为左上角的 tile×tile 区域（越界按边缘复制）打包成
/// 3×tile×tile 的 CHW float（0..1）。
fn pack_tile(dst: &mut [f32], rgb: &[u8], w: usize, h: usize, sx: usize, sy: usize, tile: usize) {
    const INV: f32 = 1.0 / 255.0;
    let n = tile * tile;
    let (r, rest) = dst.split_at_mut(n);
    let (g, b) = rest.split_at_mut(n);
    let full_x = sx + tile <= w;
    for ty in 0..tile {
        let py = (sy + ty).min(h - 1);
        let row = &rgb[py * w * 3..py * w * 3 + w * 3];
        let off = ty * tile;
        let r_row = &mut r[off..off + tile];
        let g_row = &mut g[off..off + tile];
        let b_row = &mut b[off..off + tile];
        if full_x {
            let src = &row[sx * 3..sx * 3 + tile * 3];
            for tx in 0..tile {
                let p = tx * 3;
                r_row[tx] = src[p] as f32 * INV;
                g_row[tx] = src[p + 1] as f32 * INV;
                b_row[tx] = src[p + 2] as f32 * INV;
            }
        } else {
            for tx in 0..tile {
                let px = (sx + tx).min(w - 1);
                let p = px * 3;
                r_row[tx] = row[p] as f32 * INV;
                g_row[tx] = row[p + 1] as f32 * INV;
                b_row[tx] = row[p + 2] as f32 * INV;
            }
        }
    }
}

pub struct UpscaleEngine {
    env: Environment,
    model_path: PathBuf,
    device_id: i32,
    session: Option<Session>,
    binding: Option<IoBinding>,
    capture: bool,
    /// 捕获模式第一次运行失败时的兜底：改回普通会话重试一次。
    capture_fallback_used: bool,
    input_name: String,
    output_name: String,
    mode: OutMode,
    /// 复用输入张量（IoBinding 路径），避免每块 clone 整块输入。
    input_tensor: Option<Tensor<f32>>,
    tile: usize,
    base_tile: usize,
    pad: usize,
    scale: usize,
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
        let env = runtime.env().clone();
        let io = probe_model_io(&env, model_path)?;
        if io.input_ty.tensor_type() != Some(TensorElementType::Float32) {
            return Err(InferenceError::ModelLoad(format!(
                "模型 {} 的输入不是 float32（{:?}），不受支持",
                model_path.display(),
                io.input_ty.tensor_type()
            )));
        }
        let mode = match io.output_ty.tensor_type() {
            Some(TensorElementType::Uint8) => OutMode::U8Nhwc,
            Some(TensorElementType::Float32) => OutMode::F32Chw,
            other => {
                return Err(InferenceError::ModelLoad(format!(
                    "模型 {} 的输出类型不受支持（{other:?}）",
                    model_path.display()
                )))
            }
        };
        let overrides = spatial_overrides(&io.input_ty, opts.tile as i64, opts.tile as i64);
        let mut engine = Self {
            env,
            model_path: model_path.to_path_buf(),
            device_id: opts.device_id,
            session: None,
            binding: None,
            capture: false,
            capture_fallback_used: false,
            input_name: io.input_name,
            output_name: io.output_name,
            mode,
            input_tensor: None,
            tile: opts.tile,
            base_tile: opts.tile,
            pad: opts.tile_pad,
            scale: opts.scale,
            downgrades: 0,
        };
        if mode == OutMode::U8Nhwc {
            // 先试图开启 DirectML 图捕获；失败则退回普通会话（仍可用，只是慢）。
            match engine.build_session(&overrides, true) {
                Ok(()) => {}
                Err(e) => {
                    log_eprintln(&format!("[inference] 图捕获不可用，退回普通推理：{e}"));
                    engine.build_session(&overrides, false)?;
                }
            }
        } else {
            engine.build_session(&overrides, false)?;
        }
        Ok(engine)
    }

    /// 按当前 tile 建会话（必要时附带维度覆盖与图捕获）。先释放旧资源再建新的，
    /// 避免 DirectML 上两个捕获会话并存时创建失败。
    fn build_session(&mut self, overrides: &[(String, i64)], capture: bool) -> InferenceResult<()> {
        self.binding = None;
        self.input_tensor = None;
        self.session = None;
        let session = open_session(
            &self.env,
            &self.model_path,
            self.device_id,
            overrides,
            capture,
        )?;
        if capture {
            let binding = create_binding(&session, &self.output_name)?;
            let tensor =
                Tensor::<f32>::new(&Allocator::default(), [1usize, 3, self.tile, self.tile])
                    .map_err(|e| InferenceError::Run(format!("分配输入张量失败：{e}")))?;
            self.binding = Some(binding);
            self.input_tensor = Some(tensor);
            self.capture = true;
        } else {
            self.capture = false;
        }
        self.session = Some(session);
        Ok(())
    }

    fn rebuild_current(&mut self) -> InferenceResult<()> {
        let overrides = self.current_overrides();
        let capture = self.mode == OutMode::U8Nhwc && self.capture;
        self.build_session(&overrides, capture)
    }

    fn current_overrides(&self) -> Vec<(String, i64)> {
        let tile = self.tile as i64;
        let Some(session) = self.session.as_ref() else {
            return Vec::new();
        };
        let Some(input) = session.inputs().first() else {
            return Vec::new();
        };
        spatial_overrides(input.dtype(), tile, tile)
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
        let mut downgrades_done = 0;
        loop {
            match self.upscale_once(rgb, w, h) {
                Ok(out) => return Ok(out),
                Err(InferenceError::OutOfMemory(msg)) => {
                    if downgrades_done >= 2 || self.tile <= 128 || self.tile / 2 < 128 {
                        return Err(InferenceError::OutOfMemory(msg));
                    }
                    let next = self.tile / 2;
                    log_eprintln(&format!(
                        "[inference] 显存不足，tile {} -> {} 后重试（{msg}）",
                        self.tile, next
                    ));
                    self.tile = next;
                    self.downgrades += 1;
                    downgrades_done += 1;
                    self.rebuild_current()?;
                }
                Err(e) => {
                    // 捕获模式在个别驱动上可能到运行期才失败：退回普通会话重试一次
                    if self.capture && !self.capture_fallback_used && self.mode == OutMode::U8Nhwc {
                        self.capture_fallback_used = true;
                        log_eprintln(&format!("[inference] 图捕获执行失败，退回普通推理：{e}"));
                        let overrides = self.current_overrides();
                        self.build_session(&overrides, false)?;
                        continue;
                    }
                    return Err(e);
                }
            }
        }
    }

    fn upscale_once(&mut self, rgb: &[u8], w: usize, h: usize) -> InferenceResult<Vec<u8>> {
        match self.mode {
            OutMode::U8Nhwc => self.upscale_once_u8(rgb, w, h),
            OutMode::F32Chw => self.upscale_once_f32(rgb, w, h),
        }
    }

    /// 新版模型：输出 NHWC uint8，图捕获 + IoBinding，逐块只需 memcpy 到目标帧。
    fn upscale_once_u8(&mut self, rgb: &[u8], w: usize, h: usize) -> InferenceResult<Vec<u8>> {
        let (tile, pad, scale) = (self.tile, self.pad, self.scale);
        let (ow, oh) = (w * scale, h * scale);
        let ts = tile * scale;
        let mut dst = vec![0u8; ow * oh * 3];
        let step = tile.saturating_sub(2 * pad).max(1);
        let xs = tile_starts(w, tile, step);
        let ys = tile_starts(h, tile, step);

        if self.capture {
            let Self {
                session,
                binding,
                input_tensor,
                input_name,
                ..
            } = self;
            let session = session.as_mut().expect("capture 会话已建");
            let binding = binding.as_mut().expect("capture 绑定已建");
            let input_tensor = input_tensor.as_mut().expect("capture 输入张量已建");
            for &sy in &ys {
                for &sx in &xs {
                    {
                        let (_shape, data) = input_tensor.extract_tensor_mut();
                        pack_tile(data, rgb, w, h, sx, sy, tile);
                    }
                    binding
                        .bind_input(input_name.as_str(), &*input_tensor)
                        .map_err(|e| classify_run_error(format!("超分输入绑定失败：{e}")))?;
                    let outputs = session
                        .run_binding(binding)
                        .map_err(|e| classify_run_error(format!("超分推理失败：{e}")))?;
                    let (shape, data) = outputs[0]
                        .try_extract_tensor::<u8>()
                        .map_err(|e| InferenceError::Run(format!("读取输出失败：{e}")))?;
                    check_u8_shape(shape, ts)?;
                    blit_tile(&mut dst, ow, oh, data, ts, sx, sy, scale);
                }
            }
        } else {
            let session = self.session.as_mut().expect("普通会话已建");
            let input_name = self.input_name.clone();
            let mut buf = vec![0f32; 3 * tile * tile];
            for &sy in &ys {
                for &sx in &xs {
                    pack_tile(&mut buf, rgb, w, h, sx, sy, tile);
                    let tensor = Tensor::from_array(([1usize, 3, tile, tile], buf.clone()))
                        .map_err(|e| InferenceError::Run(e.to_string()))?;
                    let outputs = session
                        .run(ort::inputs![input_name.as_str() => tensor])
                        .map_err(|e| classify_run_error(format!("超分推理失败：{e}")))?;
                    let (shape, data) = outputs[0]
                        .try_extract_tensor::<u8>()
                        .map_err(|e| InferenceError::Run(format!("读取输出失败：{e}")))?;
                    check_u8_shape(shape, ts)?;
                    blit_tile(&mut dst, ow, oh, data, ts, sx, sy, scale);
                }
            }
        }
        Ok(dst)
    }

    /// 旧模型：NCHW float32 输出，逐块按 (v*255+0.5) 量化写回帧。
    fn upscale_once_f32(&mut self, rgb: &[u8], w: usize, h: usize) -> InferenceResult<Vec<u8>> {
        let (tile, pad, scale) = (self.tile, self.pad, self.scale);
        let (ow, oh) = (w * scale, h * scale);
        let mut dst = vec![0u8; ow * oh * 3];
        let step = tile.saturating_sub(2 * pad).max(1);
        let xs = tile_starts(w, tile, step);
        let ys = tile_starts(h, tile, step);
        let ts = tile * scale;
        let mut buf = vec![0f32; 3 * tile * tile];
        let input_name = self.input_name.clone();
        let session = self.session.as_mut().expect("会话已建");
        for &sy in &ys {
            for &sx in &xs {
                pack_tile(&mut buf, rgb, w, h, sx, sy, tile);
                let tensor = Tensor::from_array(([1usize, 3, tile, tile], buf.clone()))
                    .map_err(|e| InferenceError::Run(e.to_string()))?;
                let outputs = session
                    .run(ort::inputs![input_name.as_str() => tensor])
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

fn check_u8_shape(shape: &[i64], ts: usize) -> InferenceResult<()> {
    let ok = shape.len() == 4
        && shape[0] == 1
        && shape[1] as usize == ts
        && shape[2] as usize == ts
        && shape[3] == 3;
    if ok {
        Ok(())
    } else {
        Err(InferenceError::Run(format!(
            "输出形状 {shape:?} 与期望 [1,{ts},{ts},3] 不符（模型倍率与配置不一致？）"
        )))
    }
}

/// 把一块 NHWC u8 输出（ts×ts×3）贴到目标帧的 (sx*scale, sy*scale) 处，越界部分裁掉。
#[allow(clippy::too_many_arguments)]
fn blit_tile(
    dst: &mut [u8],
    ow: usize,
    oh: usize,
    data: &[u8],
    ts: usize,
    sx: usize,
    sy: usize,
    scale: usize,
) {
    let dx0 = sx * scale;
    let dy0 = sy * scale;
    let copy_w = ow.saturating_sub(dx0).min(ts);
    let copy_h = oh.saturating_sub(dy0).min(ts);
    if copy_w == 0 || copy_h == 0 {
        return;
    }
    let row_bytes = copy_w * 3;
    for ty in 0..copy_h {
        let di = ((dy0 + ty) * ow + dx0) * 3;
        let si = ty * ts * 3;
        dst[di..di + row_bytes].copy_from_slice(&data[si..si + row_bytes]);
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

    #[test]
    fn pack_tile_clamps_edges_and_normalizes() {
        let (w, h) = (3usize, 2usize);
        let rgb: Vec<u8> = (0..w * h * 3).map(|i| (i * 37 % 256) as u8).collect();
        let mut out = vec![0f32; 3 * 4 * 4];
        pack_tile(&mut out, &rgb, w, h, 1, 1, 4);
        // 右上角越界：x 方向贴住 x=w-1=2，y 方向贴住 y=h-1=1
        let n = 16;
        let expect_r = rgb[(w + 2) * 3] as f32 / 255.0;
        assert!((out[3 * 4 + 3] - expect_r).abs() < 1e-6);
        // (1,1) 对应原图 (2,2)？ 实际 (sx+tx)=1+0=1 → px=1, py=1
        let expect_g = rgb[(w + 1) * 3 + 1] as f32 / 255.0;
        assert!((out[n + 4] - expect_g).abs() < 1e-6);
    }

    #[test]
    fn blit_tile_crops_to_frame() {
        let mut dst = vec![0u8; 4 * 4 * 3];
        // 2x2 像素的块，从 dx=3,dy=3 开始只能贴 (1,1) 个像素
        let data: Vec<u8> = (0..2 * 2 * 3).map(|i| i as u8).collect();
        blit_tile(&mut dst, 4, 4, &data, 2, 3, 3, 1);
        assert_eq!(&dst[(3 * 4 + 3) * 3..(3 * 4 + 3) * 3 + 3], &[0, 1, 2]);
        assert_eq!(&dst[0..3], &[0, 0, 0]);
    }

    #[test]
    fn spatial_overrides_fix_symbolic_dims() {
        use ort::value::{Shape, SymbolicDimensions};
        let ty = ValueType::Tensor {
            ty: TensorElementType::Float32,
            shape: Shape::new([1i64, 3, -1, -1]),
            dimension_symbols: SymbolicDimensions::new([
                String::new(),
                String::new(),
                "h".to_string(),
                "w".to_string(),
            ]),
        };
        let ov = spatial_overrides(&ty, 512, 512);
        assert_eq!(
            ov,
            vec![("h".to_string(), 512i64), ("w".to_string(), 512i64)]
        );
        let fixed = ValueType::Tensor {
            ty: TensorElementType::Float32,
            shape: Shape::new([1i64, 3, 512, 512]),
            dimension_symbols: SymbolicDimensions::empty(4),
        };
        assert!(spatial_overrides(&fixed, 512, 512).is_empty());
    }
}
