"""P0 对照：PyTorch (fp32) 输出 vs Rust ort DirectML 输出，计算 PSNR。"""
import sys
import numpy as np
import torch
from spandrel import ModelLoader


def read_ppm(path):
    with open(path, "rb") as f:
        data = f.read()
    parts = data.split(maxsplit=4)
    assert parts[0] == b"P6"
    w, h, _, body = int(parts[1]), int(parts[2]), parts[3], parts[4]
    return np.frombuffer(body, dtype=np.uint8).reshape(h, w, 3)


def main():
    ckpt, in_ppm, rust_ppm = sys.argv[1:4]
    torch.set_grad_enabled(False)
    model = ModelLoader().load_from_file(ckpt).model.eval()
    rgb = read_ppm(in_ppm).astype(np.float32) / 255.0
    x = torch.from_numpy(rgb).permute(2, 0, 1).unsqueeze(0)
    y = model(x)[0].clamp(0, 1).permute(1, 2, 0).numpy()
    y_u8 = np.rint(y * 255.0).astype(np.uint8)
    r = read_ppm(rust_ppm)
    assert r.shape == y_u8.shape, (r.shape, y_u8.shape)
    d = y_u8.astype(np.float32) - r.astype(np.float32)
    mse = float(np.mean(d * d))
    psnr = 10 * np.log10(255.0**2 / max(mse, 1e-12))
    print(f"shape={r.shape} mse={mse:.6f} psnr={psnr:.2f}dB maxdiff={float(np.abs(d).max()):.0f} meanabs={float(np.abs(d).mean()):.4f}")
    return 0 if psnr >= 45 else 1


if __name__ == "__main__":
    sys.exit(main())
