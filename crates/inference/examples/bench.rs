//! 开发用基准：直接测 UpscaleEngine 单帧耗时（不经过 worker 进程与管线）。
//! 用法：cargo run -p dxvideo-inference --release --example bench -- <model.onnx> <tile> <pad> <scale> <onnxruntime.dll> [w] [h]

use std::path::Path;
use std::time::Instant;

use dxvideo_inference::{Runtime, UpscaleEngine, UpscaleOptions};

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let model = Path::new(&a[1]);
    let tile: u32 = a[2].parse().unwrap();
    let pad: u32 = a[3].parse().unwrap();
    let scale: u32 = a[4].parse().unwrap();
    let trt = Instant::now();
    let rt = Runtime::init(Path::new(&a[5]), 0).unwrap();
    println!(
        "runtime init: {:.1} ms",
        trt.elapsed().as_secs_f64() * 1000.0
    );
    let w: usize = a.get(6).and_then(|s| s.parse().ok()).unwrap_or(1280);
    let h: usize = a.get(7).and_then(|s| s.parse().ok()).unwrap_or(720);
    let tnew = Instant::now();
    let mut eng = UpscaleEngine::new(&rt, model, UpscaleOptions::new(tile, pad, scale, 0)).unwrap();
    println!("new: {:.1} ms", tnew.elapsed().as_secs_f64() * 1000.0);
    let rgb = vec![128u8; w * h * 3];
    for i in 0..6 {
        let t = Instant::now();
        let out = eng.upscale(&rgb, w, h).unwrap();
        println!(
            "iter {i}: {:.1} ms ({} bytes, rt={})",
            t.elapsed().as_secs_f64() * 1000.0,
            out.len(),
            rt.device_id()
        );
    }
}
