"""P0 对照：RIFE PyTorch(fp32, CPU) 参考输出 vs Rust ort DirectML 输出，计算 PSNR。

Usage: check_rife_parity.py <rife_dir> <a.ppm> <b.ppm> <rust_out.ppm> [timestep] [scales]
  scales 默认 16,8,4,2,1（4.26 的 5 个 block）；4.22-lite 传 8,4,2,1
"""
import os
import sys

import numpy as np
import torch


def read_ppm(path):
    data = open(path, "rb").read()
    parts = data.split(maxsplit=4)
    assert parts[0] == b"P6"
    w, h = int(parts[1]), int(parts[2])
    return np.frombuffer(parts[4], dtype=np.uint8).reshape(h, w, 3)


def main():
    rife_dir, pa, pb, pr = sys.argv[1:5]
    ts = float(sys.argv[5]) if len(sys.argv) > 5 else 0.5
    scales = sys.argv[6] if len(sys.argv) > 6 else "16,8,4,2,1"
    scales = [float(v) if "." in v else int(v) for v in scales.split(",")]
    sys.path.insert(0, os.path.abspath(rife_dir))
    import rife_warp

    rife_warp.install()
    from IFNet_HDv3 import IFNet

    torch.set_grad_enabled(False)
    net = IFNet()
    sd = torch.load(os.path.join(rife_dir, "flownet.pkl"), map_location="cpu", weights_only=True)
    sd = {k.replace("module.", ""): v for k, v in sd.items()}
    sd = {k: v for k, v in sd.items() if not k.startswith(("teacher.", "caltime."))}
    net.load_state_dict(sd)
    net.eval()

    a = read_ppm(pa).astype(np.float32) / 255.0
    b = read_ppm(pb).astype(np.float32) / 255.0
    x = torch.from_numpy(np.ascontiguousarray(np.concatenate([a, b], axis=2))).permute(2, 0, 1).unsqueeze(0)  # 1,6,H,W
    t = torch.tensor([ts]).view(1, 1, 1, 1)
    _, _, merged = net(x, t, scales)
    y = merged[-1][0].clamp(0, 1).permute(1, 2, 0).numpy()
    y_u8 = np.rint(y * 255.0).astype(np.uint8)

    r = read_ppm(pr)
    assert r.shape == y_u8.shape, (r.shape, y_u8.shape)
    d = y_u8.astype(np.float32) - r.astype(np.float32)
    mse = float(np.mean(d * d))
    psnr = 10 * np.log10(255.0**2 / max(mse, 1e-12))
    print(f"shape={r.shape} mse={mse:.6f} psnr={psnr:.2f}dB maxdiff={float(np.abs(d).max()):.0f} meanabs={float(np.abs(d).mean()):.4f}")
    return 0 if psnr >= 45 else 1


if __name__ == "__main__":
    sys.exit(main())
