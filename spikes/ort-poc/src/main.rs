// P0 可行性门禁：用 ort (DirectML EP) 跑 Real-ESRGAN ONNX，验证可加载、可推理、可测速。
// 用法：ort-poc <onnxruntime.dll> <model.onnx> <in.ppm> <out.ppm> [runs] [ref.ppm]
use std::fs;
use std::time::Instant;

use ort::ep;
use ort::session::{Session, builder::GraphOptimizationLevel};
use ort::value::Tensor;

fn read_ppm(path: &str) -> Result<(usize, usize, Vec<u8>), String> {
    let data = fs::read(path).map_err(|e| format!("read {path}: {e}"))?;
    // 解析 P6 头：magic, width, height, maxval
    let mut tokens = Vec::new();
    let mut i = 0usize;
    while tokens.len() < 4 && i < data.len() {
        while i < data.len() && data[i].is_ascii_whitespace() {
            i += 1;
        }
        if i < data.len() && data[i] == b'#' {
            while i < data.len() && data[i] != b'\n' {
                i += 1;
            }
            continue;
        }
        let start = i;
        while i < data.len() && !data[i].is_ascii_whitespace() {
            i += 1;
        }
        tokens.push(String::from_utf8_lossy(&data[start..i]).to_string());
    }
    if tokens[0] != "P6" {
        return Err(format!("only P6 ppm supported, got {}", tokens[0]));
    }
    let w: usize = tokens[1].parse().map_err(|_| "bad width")?;
    let h: usize = tokens[2].parse().map_err(|_| "bad height")?;
    let rgb = data[i + 1..].to_vec();
    if rgb.len() < w * h * 3 {
        return Err(format!("ppm truncated: {} < {}", rgb.len(), w * h * 3));
    }
    Ok((w, h, rgb))
}

fn write_ppm(path: &str, w: usize, h: usize, rgb: &[u8]) -> Result<(), String> {
    let mut out = format!("P6\n{} {}\n255\n", w, h).into_bytes();
    out.extend_from_slice(rgb);
    fs::write(path, out).map_err(|e| format!("write {path}: {e}"))
}

fn hwc_to_chw_f32(rgb: &[u8], w: usize, h: usize) -> Vec<f32> {
    let n = w * h;
    let mut chw = vec![0f32; 3 * n];
    let (r, gb) = chw.split_at_mut(n);
    let (g, b) = gb.split_at_mut(n);
    for p in 0..n {
        r[p] = rgb[p * 3] as f32 / 255.0;
        g[p] = rgb[p * 3 + 1] as f32 / 255.0;
        b[p] = rgb[p * 3 + 2] as f32 / 255.0;
    }
    chw
}

fn chw_f32_to_hwc_u8(chw: &[f32], w: usize, h: usize) -> Vec<u8> {
    let n = w * h;
    let mut rgb = vec![0u8; n * 3];
    for p in 0..n {
        for c in 0..3 {
            let v = chw[c * n + p].clamp(0.0, 1.0);
            rgb[p * 3 + c] = (v * 255.0 + 0.5) as u8;
        }
    }
    rgb
}

fn psnr(a: &[u8], b: &[u8]) -> f64 {
    assert_eq!(a.len(), b.len());
    let mse: f64 = a
        .iter()
        .zip(b)
        .map(|(x, y)| {
            let d = *x as f64 - *y as f64;
            d * d
        })
        .sum::<f64>()
        / a.len() as f64;
    10.0 * (255.0 * 255.0 / mse.max(1e-12)).log10()
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().collect();
    if args.len() < 5 {
        eprintln!("usage: ort-poc <onnxruntime.dll> <model.onnx> <in.ppm> <out.ppm> [runs] [ref.ppm]");
        std::process::exit(2);
    }
    let (dll, model, inp, outp) = (&args[1], &args[2], &args[3], &args[4]);
    let runs: usize = args.get(5).and_then(|s| s.parse().ok()).unwrap_or(5);
    let ref_ppm = args.get(6);

    let env = ort::init_from(dll)?.with_name("10ve-poc").build()?;

    let (w, h, rgb) = read_ppm(inp)?;
    let chw = hwc_to_chw_f32(&rgb, w, h);
    println!("input {w}x{h}");

    let mut session = Session::builder(&env)?
        .with_execution_providers([ep::DirectML::default().build()])?
        .with_optimization_level(GraphOptimizationLevel::Level3)?
        .with_intra_threads(4)?
        .commit_from_file(model)?;

    let run_once = |session: &mut Session| -> Result<(Vec<i64>, Vec<f32>), Box<dyn std::error::Error>> {
        let tensor = Tensor::from_array(([1usize, 3, h, w], chw.clone()))?;
        let outputs = session.run(ort::inputs![tensor])?;
        let (shape, data) = outputs[0].try_extract_tensor::<f32>()?;
        Ok((shape.iter().map(|&d| d).collect(), data.to_vec()))
    };

    // warmup（DirectML 首次会编译算子）
    let t0 = Instant::now();
    let (shape, out) = run_once(&mut session)?;
    let first = t0.elapsed().as_secs_f64();
    println!("warmup {:.2}s output shape={shape:?}", first);

    let mut best = f64::MAX;
    let mut times = Vec::new();
    for _ in 0..runs {
        let t = Instant::now();
        let _ = run_once(&mut session)?;
        let dt = t.elapsed().as_secs_f64();
        times.push(dt);
        if dt < best {
            best = dt;
        }
    }
    let avg = times.iter().sum::<f64>() / times.len() as f64;
    let ow = shape[3] as usize;
    let oh = shape[2] as usize;
    println!(
        "runs={runs} avg={:.1}ms best={:.1}ms => {:.2} tiles/s ({w}x{h} -> {ow}x{oh})",
        avg * 1000.0,
        best * 1000.0,
        1.0 / best
    );

    let out_rgb = chw_f32_to_hwc_u8(&out, ow, oh);
    write_ppm(outp, ow, oh, &out_rgb)?;
    println!("wrote {outp}");

    if let Some(ref_path) = ref_ppm {
        let (rw, rh, rrgb) = read_ppm(ref_path)?;
        if rw != ow || rh != oh {
            return Err(format!("ref size {rw}x{rh} != out {ow}x{oh}").into());
        }
        println!("PSNR vs ref: {:.2} dB", psnr(&out_rgb, &rrgb));
    }
    Ok(())
}
