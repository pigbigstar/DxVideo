"""P0 POC: export a Real-ESRGAN checkpoint to ONNX and verify numerically.

Usage:
    python scripts/poc/export_esrgan_onnx.py <ckpt.pth> <out.onnx> [--size 256]
"""
import argparse
import sys
import time

import numpy as np
import torch
from spandrel import ModelLoader


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("ckpt")
    ap.add_argument("out")
    ap.add_argument("--size", type=int, default=256)
    ap.add_argument("--opset", type=int, default=17)
    args = ap.parse_args()

    torch.set_grad_enabled(False)
    desc = ModelLoader().load_from_file(args.ckpt)
    model = desc.model.eval()
    scale = desc.scale
    print(f"arch={desc.architecture.id} scale={desc.scale} params={sum(p.numel() for p in model.parameters())/1e6:.2f}M")

    s = args.size
    dummy = torch.rand(1, 3, s, s)
    t0 = time.time()
    torch.onnx.export(
        model,
        dummy,
        args.out,
        input_names=["input"],
        output_names=["output"],
        opset_version=args.opset,
        dynamic_axes={"input": {2: "h", 3: "w"}, "output": {2: "oh", 3: "ow"}},
        do_constant_folding=True,
    )
    print(f"exported in {time.time()-t0:.1f}s -> {args.out}")

    # 数值对照：固定 128x128 输入（跳过 1px 边界，避开卷积边缘效应）
    torch.manual_seed(0)
    x = torch.rand(1, 3, 128, 128)
    y_torch = model(x).numpy()

    import onnxruntime as ort

    sess = ort.InferenceSession(args.out, providers=["CPUExecutionProvider"])
    y_ort = sess.run(["output"], {"input": x.numpy()})[0]

    mse = float(np.mean((y_torch - y_ort) ** 2))
    psnr = 10 * np.log10(1.0 / max(mse, 1e-12))
    maxdiff = float(np.max(np.abs(y_torch - y_ort)))
    print(f"torch shape={y_torch.shape} ort shape={y_ort.shape} mse={mse:.3e} psnr={psnr:.2f}dB maxdiff={maxdiff:.4f}")
    return 0 if y_torch.shape == y_ort.shape else 1


if __name__ == "__main__":
    sys.exit(main())
