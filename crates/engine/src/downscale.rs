//! 超采样收尾：把模型放大后的 RGB24 帧缩到目标尺寸（Lanczos3，可分离卷积，按行并行）。
//!
//! 用途：4× 模型先出 4× 细节，再缩到 2× / 3×（4K）输出（Real-ESRGAN 的 `outscale` 同类做法），
//! 既提升画质，也避免 720p×4 = 5120×2880 超出 H.264 硬件编码上限（4096）。

use std::f32::consts::PI;

#[derive(Clone, Copy)]
struct Tap {
    idx: usize,
    w: f32,
}

fn lanczos3(x: f32) -> f32 {
    let ax = x.abs();
    if ax < 1e-6 {
        return 1.0;
    }
    if ax >= 3.0 {
        return 0.0;
    }
    let px = PI * x;
    let a = px / 3.0;
    (px.sin() / px) * (a.sin() / a)
}

/// 为缩小预计算每个输出像素的采样点（支持任意比例；按边界钳位并归一化，保证亮度不漂移）。
fn build_taps(in_len: usize, out_len: usize) -> Vec<Vec<Tap>> {
    let f = in_len as f32 / out_len as f32;
    let support = 3.0 * f;
    let last = in_len as i64 - 1;
    let mut table = Vec::with_capacity(out_len);
    for i in 0..out_len {
        let center = (i as f32 + 0.5) * f;
        let start = (center - support).floor() as i64;
        let end = (center + support).ceil() as i64;
        let mut taps: Vec<Tap> = Vec::new();
        let mut sum = 0.0f32;
        for j in start..end {
            let w = lanczos3((j as f32 + 0.5 - center) / f);
            if w == 0.0 {
                continue;
            }
            taps.push(Tap {
                idx: j.clamp(0, last) as usize,
                w,
            });
            sum += w;
        }
        if sum != 0.0 {
            for t in &mut taps {
                t.w /= sum;
            }
        }
        table.push(taps);
    }
    table
}

/// 把 out 按行分成若干段，每段一个线程；回调拿到 (起始行, 结束行, 该段输出缓冲)。
fn par_bands(out: &mut [u8], row_bytes: usize, f: &(impl Fn(usize, usize, &mut [u8]) + Sync)) {
    let rows = out.len() / row_bytes;
    if rows == 0 {
        return;
    }
    let threads = std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(1)
        .clamp(1, 8)
        .min(rows);
    let band = rows.div_ceil(threads).max(1);
    std::thread::scope(|s| {
        for (bi, chunk) in out.chunks_mut(band * row_bytes).enumerate() {
            let y0 = bi * band;
            let nrows = chunk.len() / row_bytes;
            s.spawn(move || f(y0, y0 + nrows, chunk));
        }
    });
}

fn to_u8(v: f32) -> u8 {
    v.round().clamp(0.0, 255.0) as u8
}

/// 将 `w×h` 的 RGB24 图像按整数 `factor` 缩小为 `(w/factor)×(h/factor)`。
///
/// `factor == 1` 返回副本；要求 `w`、`h` 都能被 `factor` 整除。
pub fn downscale_rgb(src: &[u8], w: usize, h: usize, factor: usize) -> Vec<u8> {
    assert!(factor >= 1);
    assert_eq!(src.len(), w * h * 3);
    assert!(w.is_multiple_of(factor) && h.is_multiple_of(factor));
    downscale_rgb_to(src, w, h, w / factor, h / factor)
}

/// 将 `w×h` 的 RGB24 图像用 Lanczos3 缩放到任意目标尺寸 `ow×oh`（需不大于原尺寸）。
///
/// 用于 4× 模型超采样到 3×（720p → 3840×2160 4K）这类非整数倍率。
pub fn downscale_rgb_to(src: &[u8], w: usize, h: usize, ow: usize, oh: usize) -> Vec<u8> {
    assert_eq!(src.len(), w * h * 3);
    assert!(ow > 0 && oh > 0 && ow <= w && oh <= h);
    if ow == w && oh == h {
        return src.to_vec();
    }

    let ht = build_taps(w, ow);
    let vt = build_taps(h, oh);
    let row_bytes = ow * 3;

    // 第一遍（横向）：w×h → ow×h，u8 中间结果（±0.5 舍入误差可忽略）
    let mut mid = vec![0u8; ow * h * 3];
    par_bands(&mut mid, row_bytes, &|y0, y1, out| {
        for y in y0..y1 {
            let srow = &src[y * w * 3..(y + 1) * w * 3];
            let orow = &mut out[(y - y0) * row_bytes..(y - y0 + 1) * row_bytes];
            for (x, taps) in ht.iter().enumerate() {
                let (mut r, mut g, mut b) = (0f32, 0f32, 0f32);
                for t in taps {
                    let p = t.idx * 3;
                    r += srow[p] as f32 * t.w;
                    g += srow[p + 1] as f32 * t.w;
                    b += srow[p + 2] as f32 * t.w;
                }
                let q = x * 3;
                orow[q] = to_u8(r);
                orow[q + 1] = to_u8(g);
                orow[q + 2] = to_u8(b);
            }
        }
    });

    // 第二遍（纵向）：ow×h → ow×oh
    let mut out = vec![0u8; ow * oh * 3];
    par_bands(&mut out, row_bytes, &|y0, y1, out| {
        for y in y0..y1 {
            let orow = &mut out[(y - y0) * row_bytes..(y - y0 + 1) * row_bytes];
            let taps = &vt[y];
            for (x, px) in orow.as_chunks_mut::<3>().0.iter_mut().enumerate() {
                let (mut r, mut g, mut b) = (0f32, 0f32, 0f32);
                for t in taps {
                    let p = t.idx * row_bytes + x * 3;
                    r += mid[p] as f32 * t.w;
                    g += mid[p + 1] as f32 * t.w;
                    b += mid[p + 2] as f32 * t.w;
                }
                px[0] = to_u8(r);
                px[1] = to_u8(g);
                px[2] = to_u8(b);
            }
        }
    });
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn gradient(w: usize, h: usize) -> Vec<u8> {
        let mut v = Vec::with_capacity(w * h * 3);
        for y in 0..h {
            for x in 0..w {
                v.push((x * 255 / w.max(1)) as u8);
                v.push((y * 255 / h.max(1)) as u8);
                v.push(((x + y) * 127 / (w + h).max(1)) as u8);
            }
        }
        v
    }

    #[test]
    fn downscale_sizes_follow_integer_factor() {
        let src = gradient(64, 48);
        let half = downscale_rgb(&src, 64, 48, 2);
        assert_eq!(half.len(), 32 * 24 * 3);
        let quarter = downscale_rgb(&src, 64, 48, 4);
        assert_eq!(quarter.len(), 16 * 12 * 3);
        assert_eq!(downscale_rgb(&src, 64, 48, 1), src);
    }

    #[test]
    fn downscale_supports_arbitrary_ratio() {
        // 4× 模型超采样到 3×：5120×2880 → 3840×2160 的 4/3 比例
        let src = gradient(128, 96);
        let out = downscale_rgb_to(&src, 128, 96, 96, 72);
        assert_eq!(out.len(), 96 * 72 * 3);
        // 恒色图缩放后颜色不变（权重归一化）
        let (w, h) = (96, 64);
        let color = [37u8, 128, 233];
        let mut flat = Vec::with_capacity(w * h * 3);
        for _ in 0..w * h {
            flat.extend_from_slice(&color);
        }
        let scaled = downscale_rgb_to(&flat, w, h, 72, 48);
        assert!(scaled.as_chunks::<3>().0.iter().all(|p| p == &color));
        // 同尺寸返回副本
        assert_eq!(downscale_rgb_to(&flat, w, h, w, h), flat);
    }

    #[test]
    fn downscale_preserves_constant_color() {
        let (w, h) = (96, 64);
        let color = [37u8, 128, 233];
        let mut src = Vec::with_capacity(w * h * 3);
        for _ in 0..w * h {
            src.extend_from_slice(&color);
        }
        for factor in [2usize, 4] {
            let out = downscale_rgb(&src, w, h, factor);
            assert_eq!(out.len(), (w / factor) * (h / factor) * 3);
            assert!(
                out.as_chunks::<3>().0.iter().all(|p| p == &color),
                "factor {factor}"
            );
        }
    }

    #[test]
    fn downscale_keeps_gradient_monotonic_and_in_range() {
        let (w, h) = (128, 96);
        let src = gradient(w, h);
        let out = downscale_rgb(&src, w, h, 2);
        let (ow, oh) = (w / 2, h / 2);
        // 水平渐变：从左到右 R 通道不减；垂直渐变：从上到下 G 通道不减
        for y in 0..oh {
            for x in 1..ow {
                let prev = out[(y * ow + x - 1) * 3] as i32;
                let cur = out[(y * ow + x) * 3] as i32;
                assert!(cur + 2 >= prev, "R 在 x={x},y={y} 不单调：{prev} -> {cur}");
            }
        }
        for x in 0..ow {
            for y in 1..oh {
                let prev = out[((y - 1) * ow + x) * 3 + 1] as i32;
                let cur = out[(y * ow + x) * 3 + 1] as i32;
                assert!(cur + 2 >= prev, "G 在 x={x},y={y} 不单调：{prev} -> {cur}");
            }
        }
    }
}
