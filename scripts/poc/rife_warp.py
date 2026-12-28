"""RIFE 的 warp 实现：语义与上游 `model/warplayer.py` 一致，但网格用广播构造，
使 H/W 在 ONNX 导出时保持动态（上游用 img.size() 造网格，动态导出会固化成常量）。

用法（在 import IFNet_HDv3 之前调用）：
    import rife_warp; rife_warp.install()
"""
import sys
import types

import torch
import torch.nn.functional as F


def warp(img: torch.Tensor, flow: torch.Tensor) -> torch.Tensor:
    _, _, h, w = img.shape
    xx = torch.arange(0, w, dtype=img.dtype, device=img.device).view(1, 1, 1, -1)
    yy = torch.arange(0, h, dtype=img.dtype, device=img.device).view(1, 1, -1, 1)
    gx = flow[:, 0:1] + xx
    gy = flow[:, 1:2] + yy
    # RIFE 输入需 >= 16x16 且为 64 倍数，无需 max(w-1, 1) 保护
    vx = gx * (2.0 / (w - 1)) - 1.0
    vy = gy * (2.0 / (h - 1)) - 1.0
    grid = torch.cat([vx, vy], dim=1).permute(0, 2, 3, 1)
    return F.grid_sample(img, grid, mode="bilinear", padding_mode="zeros", align_corners=True)


def install() -> None:
    """把本模块注入成 `model.warplayer`，供 IFNet_HDv3.py 的 `from model.warplayer import warp` 使用。"""
    model_pkg = types.ModuleType("model")
    warplayer = types.ModuleType("model.warplayer")
    warplayer.warp = warp
    model_pkg.warplayer = warplayer
    sys.modules["model"] = model_pkg
    sys.modules["model.warplayer"] = warplayer
