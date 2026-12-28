// P0 最小端到端管线：ffmpeg 解码(rawvideo) -> [RIFE 补帧] -> ESRGAN 分块超分(DirectML) -> ffmpeg 编码(h264)
// 用法：
//   pipe <ort.dll> <esrgan.onnx> <in.mp4> <out.mp4> [--rife <rife.onnx>] [--scale 4] [--tile 512]
//        [--pad 16] [--ffmpeg <ffmpeg.exe>] [--crf 18] [--preset veryfast] [--frames N]
use std::io::{BufWriter, Read, Write};
use std::process::{Child, Command, Stdio};
use std::time::Instant;

use ort::ep;
use ort::session::{Session, builder::GraphOptimizationLevel};
use ort::value::Tensor;

fn probe(ffmpeg: &str, path: &str) -> Result<(usize, usize, f64), String> {
    let out = Command::new(ffmpeg)
        .args(["-hide_banner", "-i", path])
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .output()
        .map_err(|e| format!("spawn ffmpeg: {e}"))?;
    let text = String::from_utf8_lossy(&out.stderr);
    let line = text
        .lines()
        .find(|l| l.contains("Video:"))
        .ok_or_else(|| format!("no video stream in probe:\n{text}"))?;
    // WxH：取第一个形如 数字x数字 且后面不是字母的 token
    let mut dims = None;
    for tok in line.split(|c: char| c == ',' || c == ' ' || c == '(' || c == ')') {
        let t = tok.trim();
        if let Some((a, b)) = t.split_once('x') {
            if let (Ok(w), Ok(h)) = (a.parse::<usize>(), b.parse::<usize>()) {
                if w >= 16 && h >= 16 {
                    dims = Some((w, h));
                    break;
                }
            }
        }
    }
    let (w, h) = dims.ok_or_else(|| format!("cannot parse size from: {line}"))?;
    // fps：优先 “30 fps” / “29.97 fps” 之前的数字
    let mut fps = 30.0_f64;
    for tok in line.split_whitespace().collect::<Vec<_>>().windows(2) {
        if tok[1].starts_with("fps") {
            if let Ok(v) = tok[0].parse::<f64>() {
                fps = v;
                break;
            }
        }
    }
    Ok((w, h, fps))
}

fn tile_starts(dim: usize, tile: usize, step: usize) -> Vec<usize> {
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

struct Esrgan {
    session: Session,
    tile: usize,
    pad: usize,
    scale: usize,
    tile_in: Vec<f32>,
}

impl Esrgan {
    fn new(
        env: &ort::environment::Environment,
        model: &str,
        tile: usize,
        pad: usize,
        scale: usize,
    ) -> Result<Self, String> {
        let session = Session::builder(env)
            .map_err(|e| e.to_string())?
            .with_execution_providers([ep::DirectML::default().build()])
            .map_err(|e| format!("dml ep: {e}"))?
            .with_optimization_level(GraphOptimizationLevel::Level3)
            .map_err(|e| e.to_string())?
            .commit_from_file(model)
            .map_err(|e| format!("load esrgan: {e}"))?;
        Ok(Self {
            session,
            tile,
            pad,
            scale,
            tile_in: vec![0.0; 3 * tile * tile],
        })
    }

    /// 输入 rgb (w*h*3)，返回放大后的 rgb (w*scale, h*scale)
    fn upscale(&mut self, rgb: &[u8], w: usize, h: usize) -> Result<Vec<u8>, String> {
        let (tile, pad, scale) = (self.tile, self.pad, self.scale);
        let (ow, oh) = (w * scale, h * scale);
        let mut dst = vec![0u8; ow * oh * 3];
        let step = tile.saturating_sub(2 * pad).max(1);
        let xs = tile_starts(w, tile, step);
        let ys = tile_starts(h, tile, step);
        let ts = tile * scale; // 输出 tile 边长

        for &sy in &ys {
            for &sx in &xs {
                // 组装 tile 输入（越界用边缘复制）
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
                let tensor = Tensor::from_array(([1usize, 3, tile, tile], buf.clone()))
                    .map_err(|e| e.to_string())?;
                let outputs = self
                    .session
                    .run(ort::inputs![tensor])
                    .map_err(|e| format!("esrgan run: {e}"))?;
                let (shape, data) = outputs[0]
                    .try_extract_tensor::<f32>()
                    .map_err(|e| format!("extract: {e}"))?;
                let ohs = shape[2] as usize;
                let ows = shape[3] as usize;
                if ohs != ts || ows != ts {
                    return Err(format!("unexpected tile out {ows}x{ohs} (want {ts})"));
                }
                // 写回（后写的 tile 覆盖重叠区）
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

struct Rife {
    session: Session,
}

impl Rife {
    fn new(env: &ort::environment::Environment, model: &str) -> Result<Self, String> {
        let session = Session::builder(env)
            .map_err(|e| e.to_string())?
            .with_execution_providers([ep::DirectML::default().build()])
            .map_err(|e| format!("dml ep: {e}"))?
            .with_optimization_level(GraphOptimizationLevel::Level3)
            .map_err(|e| e.to_string())?
            .commit_from_file(model)
            .map_err(|e| format!("load rife: {e}"))?;
        Ok(Self { session })
    }

    /// a,b: rgb w*h*3；内部 pad 到 64 倍数，输出裁回 w*h*3
    fn interp(&mut self, a: &[u8], b: &[u8], w: usize, h: usize) -> Result<Vec<u8>, String> {
        let (pw, ph) = (w.div_ceil(64) * 64, h.div_ceil(64) * 64);
        let mut ta = vec![0f32; 3 * ph * pw];
        let mut tb = vec![0f32; 3 * ph * pw];
        for c in 0..3 {
            let pa = &mut ta[c * ph * pw..(c + 1) * ph * pw];
            let pb = &mut tb[c * ph * pw..(c + 1) * ph * pw];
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
        let t_a = Tensor::from_array(([1usize, 3, ph, pw], ta)).map_err(|e| e.to_string())?;
        let t_b = Tensor::from_array(([1usize, 3, ph, pw], tb)).map_err(|e| e.to_string())?;
        let t_t = Tensor::from_array(([1usize, 1, 1, 1], vec![0.5f32])).map_err(|e| e.to_string())?;
        let outputs = self
            .session
            .run(ort::inputs!["img0" => t_a, "img1" => t_b, "timestep" => t_t])
            .map_err(|e| format!("rife run: {e}"))?;
        let (shape, data) = outputs[0]
            .try_extract_tensor::<f32>()
            .map_err(|e| format!("extract: {e}"))?;
        let (oh, ow) = (shape[2] as usize, shape[3] as usize);
        let mut rgb = vec![0u8; w * h * 3];
        for c in 0..3 {
            for y in 0..h {
                for x in 0..w {
                    let v = data[c * ow * oh + y * ow + x].clamp(0.0, 1.0);
                    rgb[(y * w + x) * 3 + c] = (v * 255.0 + 0.5) as u8;
                }
            }
        }
        Ok(rgb)
    }
}

fn read_frame<R: Read>(r: &mut R, buf: &mut [u8]) -> std::io::Result<bool> {
    let mut filled = 0;
    while filled < buf.len() {
        let n = r.read(&mut buf[filled..])?;
        if n == 0 {
            return Ok(filled == buf.len());
        }
        filled += n;
    }
    Ok(true)
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().collect();
    if args.len() < 5 {
        eprintln!("usage: pipe <ort.dll> <esrgan.onnx> <in.mp4> <out.mp4> [--rife model] [--scale 4] [--tile 512] [--pad 16] [--ffmpeg path] [--crf 18] [--preset veryfast] [--frames N]");
        std::process::exit(2);
    }
    let (dll, esr_model, inp, outp) = (&args[1], &args[2], &args[3], &args[4]);
    let mut rife_model: Option<String> = None;
    let mut scale = 4usize;
    let mut tile = 512usize;
    let mut pad = 16usize;
    let mut ffmpeg = "ffmpeg".to_string();
    let mut crf = "18".to_string();
    let mut preset = "veryfast".to_string();
    let mut limit = usize::MAX;
    let mut skip_sr = false;
    let mut cut_thr = 20.0f32;
    let mut i = 5;
    while i < args.len() {
        match args[i].as_str() {
            "--rife" => {
                rife_model = Some(args[i + 1].clone());
                i += 2;
            }
            "--scale" => {
                scale = args[i + 1].parse()?;
                i += 2;
            }
            "--tile" => {
                tile = args[i + 1].parse()?;
                i += 2;
            }
            "--pad" => {
                pad = args[i + 1].parse()?;
                i += 2;
            }
            "--ffmpeg" => {
                ffmpeg = args[i + 1].clone();
                i += 2;
            }
            "--crf" => {
                crf = args[i + 1].clone();
                i += 2;
            }
            "--preset" => {
                preset = args[i + 1].clone();
                i += 2;
            }
            "--frames" => {
                limit = args[i + 1].parse()?;
                i += 2;
            }
            "--skip-sr" => {
                skip_sr = true;
                i += 1;
            }
            "--cut-threshold" => {
                cut_thr = args[i + 1].parse()?;
                i += 2;
            }
            other => return Err(format!("unknown arg {other}").into()),
        }
    }

    let (w, h, fps) = probe(&ffmpeg, inp)?;
    let out_fps = if rife_model.is_some() { fps * 2.0 } else { fps };
    let (ow, oh) = if skip_sr { (w, h) } else { (w * scale, h * scale) };
    println!(
        "input {w}x{h}@{fps:.3}fps -> {ow}x{oh}@{out_fps:.3}fps, tile={tile} pad={pad} skip_sr={skip_sr} rife={rife_model:?} cut_thr={cut_thr}"
    );

    let env = ort::init_from(dll)
        .map_err(|e| format!("ort init: {e}"))?
        .with_name("10ve-poc-pipe")
        .build()
        .map_err(|e| format!("ort env: {e}"))?;
    let mut esr = if skip_sr {
        None
    } else {
        Some(Esrgan::new(&env, esr_model, tile, pad, scale)?)
    };
    let mut rife = match &rife_model {
        Some(p) => Some(Rife::new(&env, p)?),
        None => None,
    };

    // 解码：rawvideo rgb24 -> stdout
    let mut dec: Child = Command::new(&ffmpeg)
        .args(["-hide_banner", "-loglevel", "error", "-i", inp, "-f", "rawvideo", "-pix_fmt", "rgb24", "-"])
        .stdout(Stdio::piped())
        .stderr(Stdio::inherit())
        .spawn()?;
    let mut dec_out = dec.stdout.take().unwrap();

    // 编码：stdin rawvideo -> libx264 mp4
    let mut enc: Child = Command::new(&ffmpeg)
        .args([
            "-hide_banner", "-loglevel", "error", "-y",
            "-f", "rawvideo", "-pix_fmt", "rgb24",
            "-s", &format!("{ow}x{oh}"),
            "-r", &format!("{out_fps:.6}"),
            "-i", "-",
            "-c:v", "libx264", "-preset", &preset, "-crf", &crf, "-pix_fmt", "yuv420p",
            "-movflags", "+faststart",
            outp,
        ])
        .stdin(Stdio::piped())
        .stderr(Stdio::inherit())
        .spawn()?;
    let mut enc_in = BufWriter::new(enc.stdin.take().unwrap());

    let t_all = Instant::now();
    let mut n_in = 0usize;
    let mut n_out = 0usize;
    let mut t_up = 0.0f64;
    let mut t_rife = 0.0f64;

    let emit = |esr: &mut Option<Esrgan>,
                    enc_in: &mut BufWriter<_>,
                    rgb: &[u8],
                    n_out: &mut usize,
                    t_up: &mut f64|
     -> Result<(), Box<dyn std::error::Error>> {
        match esr {
            Some(model) => {
                let t = Instant::now();
                let up = model.upscale(rgb, w, h)?;
                *t_up += t.elapsed().as_secs_f64();
                enc_in.write_all(&up)?;
            }
            None => enc_in.write_all(rgb)?,
        }
        *n_out += 1;
        Ok(())
    };

    // 切镜检测：低分辨率采样的平均绝对差（0..255）
    let scene_mad = |a: &[u8], b: &[u8]| -> f32 {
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
        sum as f32 / cnt as f32
    };

    let frame_bytes = w * h * 3;
    let mut fa = vec![0u8; frame_bytes];
    let mut fb = vec![0u8; frame_bytes];

    if rife.is_some() {
        // 第一帧
        if !read_frame(&mut dec_out, &mut fa)? {
            return Err("input has no frames".into());
        }
        n_in = 1;
        loop {
            let has_b = read_frame(&mut dec_out, &mut fb)?;
            if !has_b {
                emit(&mut esr, &mut enc_in, &fa, &mut n_out, &mut t_up)?;
                break;
            }
            n_in += 1;
            emit(&mut esr, &mut enc_in, &fa, &mut n_out, &mut t_up)?;
            let mad = scene_mad(&fa, &fb);
            if mad >= cut_thr {
                // 切镜：不跨镜头插值，复制当前帧保持时长
                println!("scene cut at in-frame {n_in}: mad={mad:.1} >= {cut_thr:.1} -> duplicate frame, skip rife");
                emit(&mut esr, &mut enc_in, &fa, &mut n_out, &mut t_up)?;
            } else {
                let t = Instant::now();
                let mid = rife.as_mut().unwrap().interp(&fa, &fb, w, h)?;
                t_rife += t.elapsed().as_secs_f64();
                emit(&mut esr, &mut enc_in, &mid, &mut n_out, &mut t_up)?;
            }
            std::mem::swap(&mut fa, &mut fb);
            if n_in >= limit {
                emit(&mut esr, &mut enc_in, &fa, &mut n_out, &mut t_up)?;
                break;
            }
            if n_in % 10 == 0 {
                println!("decoded {n_in} frames, wrote {n_out} frames, elapsed {:.1}s", t_all.elapsed().as_secs_f64());
            }
        }
    } else {
        while read_frame(&mut dec_out, &mut fa)? {
            n_in += 1;
            emit(&mut esr, &mut enc_in, &fa, &mut n_out, &mut t_up)?;
            if n_in % 10 == 0 {
                println!("decoded {n_in} frames, wrote {n_out} frames, elapsed {:.1}s", t_all.elapsed().as_secs_f64());
            }
            if n_in >= limit {
                break;
            }
        }
    }
    drop(enc_in);
    let enc_status = enc.wait()?;
    let _ = dec.kill();
    let _ = dec.wait();
    let total = t_all.elapsed().as_secs_f64();
    println!(
        "done: in={n_in} out={n_out} total={total:.2}s (upscale {t_up:.2}s, rife {t_rife:.2}s, rest {:.2}s) encoder_exit={enc_status}",
        total - t_up - t_rife
    );
    Ok(())
}
