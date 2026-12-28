"""Export a spandrel-loadable checkpoint (.safetensors/.pth) to ONNX with dynamic H/W.

Usage:
  python export_spandrel_onnx.py <ckpt> <out.onnx> [--size 256] [--fp16] [--opset 17]

Input : input [1,3,H,W] float32, RGB in 0..1
Output: output [1,3,H*scale,W*scale] float32 (or float16 if --fp16 and input is fp16)
"""
import argparse

import torch
import torch.nn as nn
from spandrel import ModelLoader


class Wrap(nn.Module):
    def __init__(self, desc):
        super().__init__()
        self.desc = desc

    def forward(self, x):
        return self.desc(x)


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("ckpt")
    ap.add_argument("out")
    ap.add_argument("--size", type=int, default=256)
    ap.add_argument("--fp16", action="store_true")
    ap.add_argument("--opset", type=int, default=17)
    args = ap.parse_args()

    torch.set_grad_enabled(False)
    desc = ModelLoader().load_from_file(args.ckpt)
    desc.eval()
    for p in desc.model.parameters():
        p.requires_grad_(False)
    print(f"arch={desc.architecture.name} scale={desc.scale} input_channels={desc.input_channels} size={args.size}")

    net = Wrap(desc).eval()
    n = args.size
    x = torch.rand(1, 3, n, n, dtype=torch.float32)
    if args.fp16:
        # 注意：Wrap 持有的是 spandrel 描述符（不是 nn.Module 子模块），
        # 必须对描述符本身调 half()，否则权重仍是 fp32 而输入是 fp16。
        desc.half()
        x = x.half()
    y = net(x)
    print("out", tuple(y.shape), y.dtype, float(y.min()), float(y.max()))

    torch.onnx.export(
        net,
        (x,),
        args.out,
        input_names=["input"],
        output_names=["output"],
        dynamic_axes={"input": {2: "h", 3: "w"}, "output": {2: "h_out", 3: "w_out"}},
        opset_version=args.opset,
        do_constant_folding=True,
        dynamo=False,
    )
    print("saved", args.out)


if __name__ == "__main__":
    main()
