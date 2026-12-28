"""Export RIFE 4.26 (IFNet_HDv3) to ONNX with dynamic spatial dims.

Usage:
  python export_rife_onnx.py <rife_dir> <out.onnx> [--size 256]

<rife_dir> must contain IFNet_HDv3.py and flownet.pkl (see docs/poc/P0-report.md for source).
Inputs : img0 [N,3,H,W], img1 [N,3,H,W], timestep [N,1,1,1]  (values in 0..1, RGB)
Output : merged frame [N,3,H,W]
"""
import argparse
import os
import sys

import torch
import torch.nn as nn


class RifeWrapper(nn.Module):
    def __init__(self, net, scales=(16, 8, 4, 2, 1)):
        super().__init__()
        self.net = net
        self.scales = list(scales)

    def forward(self, img0, img1, timestep):
        x = torch.cat((img0, img1), 1)
        _, _, merged = self.net(x, timestep, self.scales)
        return merged[-1]


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("rife_dir")
    ap.add_argument("out")
    ap.add_argument("--size", type=int, default=256)
    ap.add_argument(
        "--scales",
        default="16,8,4,2,1",
        help="IFNet 各 stage 的 scale 列表：4.26 为 16,8,4,2,1（5 个 block）；4.22-lite 为 8,4,2,1（4 个 block）",
    )
    args = ap.parse_args()
    scales = tuple(float(v) if "." in v else int(v) for v in args.scales.split(","))

    rife_dir = os.path.abspath(args.rife_dir)
    sys.path.insert(0, rife_dir)
    import rife_warp  # noqa: E402

    rife_warp.install()  # 必须在 import IFNet_HDv3 之前
    from IFNet_HDv3 import IFNet  # noqa: E402

    net = IFNet()
    sd = torch.load(os.path.join(rife_dir, "flownet.pkl"), map_location="cpu", weights_only=True)
    sd = {k.replace("module.", ""): v for k, v in sd.items()}
    # drop auxiliary modules that only exist for training (teacher / caltime)
    aux = ("teacher.", "caltime.")
    skipped = sorted(k for k in sd if k.startswith(aux))
    sd = {k: v for k, v in sd.items() if k not in skipped}
    missing, unexpected = net.load_state_dict(sd, strict=False)
    if unexpected or missing:
        raise SystemExit(f"missing={missing[:5]} unexpected={unexpected[:5]}")
    print(f"loaded {len(sd)} tensors, skipped {len(skipped)} aux keys")
    net.eval()
    model = RifeWrapper(net, scales).eval()

    h = w = args.size
    img0 = torch.rand(1, 3, h, w)
    img1 = torch.rand(1, 3, h, w)
    ts = torch.tensor([0.5]).view(1, 1, 1, 1)

    with torch.no_grad():
        out = model(img0, img1, ts)
    print("torch out", tuple(out.shape), float(out.mean()))

    torch.onnx.export(
        model,
        (img0, img1, ts),
        args.out,
        opset_version=17,
        input_names=["img0", "img1", "timestep"],
        output_names=["out"],
        dynamic_axes={
            "img0": {0: "n", 2: "h", 3: "w"},
            "img1": {0: "n", 2: "h", 3: "w"},
            "timestep": {0: "n"},
            "out": {0: "n", 2: "h", 3: "w"},
        },
        do_constant_folding=True,
        dynamo=False,
    )
    print("exported", args.out, os.path.getsize(args.out), "bytes")


if __name__ == "__main__":
    main()
