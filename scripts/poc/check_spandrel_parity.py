"""对照：spandrel 加载的 PyTorch 权重 vs DirectML 跑 ONNX 的输出（PPM），算 PSNR。

Usage: check_spandrel_parity.py <ckpt> <in.ppm> <out_dml.ppm>
"""
import sys

import numpy as np
import torch
from spandrel import ModelLoader


def read_ppm(path):
    data = open(path, "rb").read()
    parts = data.split(maxsplit=4)
    assert parts[0] == b"P6"
    w, h = int(parts[1]), int(parts[2])
    return np.frombuffer(parts[4], dtype=np.uint8).reshape(h, w, 3)


def main():
    ckpt, in_ppm, out_ppm = sys.argv[1:4]
    torch.set_grad_enabled(False)
    desc = ModelLoader().load_from_file(ckpt)
    desc.eval()
    img = read_ppm(in_ppm)
    x = torch.from_numpy((img.astype(np.float32) / 255.0).transpose(2, 0, 1)[None])
    y = desc(x)[0].clamp(0, 1).permute(1, 2, 0).numpy()
    y_u8 = np.rint(y * 255.0).astype(np.uint8)
    r = read_ppm(out_ppm)
    assert r.shape == y_u8.shape, (r.shape, y_u8.shape)
    d = y_u8.astype(np.float32) - r.astype(np.float32)
    mse = float(np.mean(d * d))
    psnr = 10 * np.log10(255.0**2 / max(mse, 1e-12))
    print(f"shape={r.shape} psnr={psnr:.2f}dB maxdiff={float(np.abs(d).max()):.0f} meanabs={float(np.abs(d).mean()):.4f}")
    return 0 if psnr >= 40 else 1


if __name__ == "__main__":
    sys.exit(main())
