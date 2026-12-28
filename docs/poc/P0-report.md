# P0 可行性门禁 · 过程报告

> 日期：2025-12-29 ｜ 状态：进行中（超分链路已通过，补帧与整条管线待做）

## 1. 环境结论

| 项 | 结果 |
|---|---|
| 系统 | Windows 11 x64，RTX 3080 10GB，驱动 621.40 |
| Rust | rustup + stable 1.101.0；本机**无 MSVC Build Tools 且无管理员权限** |
| 链接方案 | 改用 `stable-x86_64-pc-windows-gnu` + 便携 w64devkit（`D:\tools\w64devkit`）+ 空 `libgcc_eh.a` 占位；已验证 `hello world` 可编译运行 |
| 遗留风险 | 官方 Tauri 在 Windows 仅支持 MSVC。P2 前需二选一：用户批准一次 UAC 安装 VS Build Tools；或实测 GNU 目标下 Tauri 是否可用。P0/P1 不受影响 |
| 推理运行时 | `onnxruntime.dll`（DirectML 构建，1.24.4）+ `DirectML.dll`，共 ~39.6MB，零安装、可随包分发；**无需 NVIDIA 库** |
| 辅助工具 | 本机 Python 3.13 + torch 2.16.0+cpu + spandrel 0.4.2，仅用于导出 ONNX 与做对照，不是运行时依赖 |
| ffmpeg | 暂用 `%LOCALAPPDATA%\REAL-Video-Enhancer\bin\ffmpeg.exe`（2025-05-12 构建）做测试片；打包时另行处理 |

### 复现命令（PowerShell / Git Bash）

```bash
export PATH="/d/tools/w64devkit/w64devkit/bin:/c/Users/zxc/.cargo/bin:$PATH"
# 导出 ONNX
python scripts/poc/export_esrgan_onnx.py docs/poc/cache/RealESRGAN_x4plus_anime_6B.pth docs/poc/cache/esrgan_x4plus_anime.onnx
# Rust 构建
cd spikes/ort-poc && cargo +stable-x86_64-pc-windows-gnu build --release
# 推理（DirectML）
cd docs/poc/cache
export PATH="$PWD/ort-runtime:$PATH"
../../../spikes/ort-poc/target/release/ort-poc.exe ort-runtime/onnxruntime.dll esrgan_x4plus_anime.onnx in_512.ppm out_rust.ppm 5
# 与 PyTorch 对照
python ../../../scripts/poc/check_esrgan_parity.py RealESRGAN_x4plus_anime_6B.pth in_512.ppm out_rust.ppm
```

## 2. 已验证结果

### 2.1 ONNX 导出（Real-ESRGAN x4plus-anime 6B，17.9MB 官方权重）

| 项 | 结果 |
|---|---|
| 导出 | torch.onnx（opset 17，动态 H/W，`input`/`output`），6.3s |
| 数值（128×128，ort CPU vs torch fp32） | PSNR 120.00 dB，maxdiff 0.0000 |

### 2.2 Rust + ort 2.0.0-rc.15 + DirectML（512×512 → 2048×2048，fp32）

| 项 | 结果 |
|---|---|
| warmup（含 DirectML 算子编译） | 1.22 s |
| 单 tile 平均 | 216.1 ms（最优 210.9 ms），≈ 4.74 tiles/s |
| 与 PyTorch fp32 对照（u8 量化后） | **PSNR 92.39 dB**，maxdiff 1/255，meanabs 0.0000 |

**门禁 1（PSNR ≥ 45 dB）：通过，余量很大。**

## 3. 未决事项

- [ ] 速度门禁：需与上游 ncnn 路径在同一测试片上对比；当前 512 tile 216ms（fp32），待评估 fp16 与 tile 大小优化
- [ ] RIFE 4.26 / 4.22-lite 导出 ONNX + 插帧验证
- [ ] 最小 ffmpeg 管线（解码 → 推理 → 编码）3 秒 720p 测试片
- [ ] 其余 7 个模型可用性（OpenProteus、Nomos8k-SPAN、AnimeJaNai、DeH264、DRUNet、Real-ESRGAN x4plus）

## 4. 临时文件（已 gitignore）

`docs/poc/cache/`：pth 权重、导出的 onnx、`ort-runtime/`、测试片与 PPM 帧。
