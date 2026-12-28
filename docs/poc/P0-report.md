# P0 可行性门禁 · 结论报告

> 日期：2025-12-29 ｜ 状态：**三条门禁全部通过**（另有 2 项不阻塞 P1 的遗留：其余 7 个模型导出、Tauri 构建链）
> 环境：Windows 11 x64 ｜ RTX 3080 10GB ｜ 驱动 621.40 ｜ 本机无 MSVC / 无管理员权限

## 0. 一句话结论

“Rust + ONNX Runtime (DirectML) + ffmpeg”路线**成立**：质量与 PyTorch 参考对齐，速度在 fp16 下反超上游 ncnn-vulkan（512 tile：119.6ms vs 188.1ms），RIFE 补帧与切镜保护可用，3 秒 720p 测试片已走完整条管线产出 5K@60fps mp4。**可以进入 P1。**

| # | 门禁 | 标准 | 实测 | 结果 |
|---|---|---|---|---|
| 1 | 超分质量 | 同帧 PSNR ≥ 45 dB（vs PyTorch fp32） | DirectML fp32：**92.39 dB**；fp16：**57.51 dB**（maxdiff 7/255） | ✅ |
| 2 | 超分速度 | ≥ 上游 ncnn-vulkan 路径 | 512 tile：DML+fp16 **119.6 ms** vs ncnn **188.1 ms**（快 1.57×） | ✅ |
| 3 | 补帧 | RIFE 出帧正确、切镜不鬼影 | 插帧 PSNR **100.28 dB**（maxdiff 1）；切镜检测命中并复制帧，无混合鬼影 | ✅ |

---

## 1. 环境结论

| 项 | 结果 |
|---|---|
| 系统 / GPU | Windows 11 x64，RTX 3080 10GB（device 0），另有 AMD 核显（device 1，比独显慢约 28×） |
| Rust | rustup stable 1.101.0；本机**无 MSVC Build Tools 且无管理员权限** |
| 链接方案 | `stable-x86_64-pc-windows-gnu` + 便携 w64devkit（`D:\tools\w64devkit`）+ 空 `libgcc_eh.a` 占位；已编译运行 |
| 遗留风险 | 官方 Tauri 在 Windows 仅支持 MSVC。P2 前需二选一：一次 UAC 安装 VS Build Tools；或实测 GNU 目标能否编 Tauri。**P1 不受影响** |
| 推理运行时 | `onnxruntime.dll`（DirectML 构建 1.24.4）+ `DirectML.dll` + `onnxruntime_providers_shared.dll`，共 **~38MB**，零安装、可随包分发；**无任何 NVIDIA 库** |
| ffmpeg | 暂用 `%LOCALAPPDATA%\REAL-Video-Enhancer\bin\ffmpeg.exe`（2025-05 构建），仅作 POC；打包时另行处理 |
| 辅助 Python（仅导出/对照，非运行依赖） | 3.13.14 + torch 2.16.0+cpu、spandrel 0.4.2、onnx 1.24.0、onnxruntime-directml 1.24.4、onnxconverter-common 1.16.0、ncnn 1.0.20261020 |

## 2. 超分：Real-ESRGAN x4plus-anime

- 权重：`RealESRGAN_x4plus_anime_6B.pth`（官方 release v0.2.2.4；sha256 `f872d837…5e99da`）
- 导出：`scripts/poc/export_esrgan_onnx.py`，opset 17，动态 H/W；ort CPU vs torch fp32：PSNR 120 dB、maxdiff 0
- fp16：`scripts/poc/convert_fp16.py`（`convert_float_to_float16(keep_io_types=True)`），9.3MB 单文件

| 变体 | 512 tile 平均（best） | 吞吐 | 相对 PyTorch fp32 | 备注 |
|---|---|---|---|---|
| Rust `ort` DirectML fp32 | 216.1 ms（210.9） | 4.74 tiles/s | 92.39 dB，maxdiff 1 | 首次 warmup 1.22s；已把输出每 tile 拷一遍 |
| Python `onnxruntime-directml` fp32 | 185.4 ms（184.3） | 5.43 tiles/s | 同上（同模型同 EP） | 作为 EP 裸速基线 |
| **Python DML fp16（采用）** | **119.6 ms（119.1）** | **8.40 tiles/s** | **57.51 dB，maxdiff 7/255，meanabs 0.11** | 计算全 fp16，IO 仍 fp32 |
| 上游 ncnn-vulkan（fp16 storage/packed） | 190.4 ms（188.1） | 5.32 tiles/s | 与 DML fp32 差 49.7 dB（不同实现的正常差异） | 上游 `UpscaleNCNNMode` 同设置复现 |

**结论与注意**
- 默认发布 **fp16 ONNX**（质量损失肉眼不可辨，速度 +58%）；fp32 留作校验基准。
- **必须显式选卡**：`device_id=1`（核显）只有 0.23 tiles/s。
- Rust fp32 比 Python DML 慢约 30ms/tile，来源是每 tile 复制输入/输出缓冲；P1 用缓冲复用 / `IoBinding` 消掉（不阻塞）。
- ncnn 的基准是单 512×512 tile（上游实际会加 10px tile pad，略慢）；对比口径已写在脚本里。

## 3. 补帧：RIFE 4.26

- 来源：Hugging Face `lopi999/rife_v4.26`（`IFNet_HDv3.py` + `flownet.pkl` 24.6MB，sha256 `45c7f741…6f53f`；checkpoint 含 40 个仅训练用的 teacher/caltime 张量，加载时丢弃）
- 导出：`scripts/poc/export_rife_onnx.py`，输入 `img0/img1 [N,3,H,W]` + `timestep [N,1,1,1]`，输出 `[N,3,H,W]`，opset 17 动态 H/W。
  - 上游 `warplayer.warp` 用 `img.size()` 造网格，动态导出会把 H/W 固化成常量；`scripts/poc/rife_warp.py` 用广播重写，并在导入 `IFNet_HDv3` 前注入为 `model.warplayer`；语义不变（bilinear、`align_corners=True`、零填充）。

| 项 | 实测 |
|---|---|
| 正确性（1280×768，DirectML vs PyTorch fp32 CPU） | **PSNR 100.28 dB，maxdiff 1**，meanabs 0.0000 |
| 速度（1280×768，DirectML fp32） | warmup 0.84s；**29.0 ms/帧**，≈34.5 帧/秒（720p 源补到 60fps 只占约 0.9 倍实时） |
| 输入对齐 | ⚠️ **H、W 必须是 64 的倍数**。RIFE 4.26 的 scale_list 是 `[16,8,4,2,1]`，720p 会在内部变成 45→23→12→…→768 导致尺寸错位（`BroadcastIterator` 报错）。管线做法：边缘复制 pad 到 64 倍数，推理后裁回。 |
| 切镜 | 低分辨率采样（步长 4）平均绝对差 MAD：正常相邻帧约 1–8，硬切 124.1。阈值 20 命中后**不跨镜头插值、复制当前帧**。见下方对比。 |

**切镜对比（n=59 输出帧，输入 f29→f30 为硬切）**
- 不做保护：RIFE 硬插 → 两镜头大幅混合的鬼影帧（`docs/poc/cache/cut_naive_f59.png`）
- 加保护：命中 mad=124.1 → 复制 f29，画面干净（`docs/poc/cache/cut_guard_f59.png`）

> 阈值 20 只在合成素材上验证过；真实番剧/影视的闪白、快速运镜会误判，P1 需用真实片段校准（或叠加直方图差 / 运动幅度双条件）。

## 4. 最小端到端管线（`spikes/ort-poc/src/bin/pipe.rs`）

```
ffmpeg 解码 → rawvideo rgb24 (stdout pipe)
   → [可选] RIFE 4.26（pad 64，切镜守卫）
   → ESRGAN 分块：tile 512 / 重叠 pad 16 / 边缘复制 / 末块对齐到边界（保证单一输入形状，DML 只编译一次）
   → ffmpeg 编码 libx264 + faststart（stdin pipe）
```

- 分块策略：1280×720 → x 起点 `[0, 480, 768]`、y 起点 `[0, 208]`，共 6 tiles；后画的 tile 覆盖重叠区，重叠 32px 足够盖住 16px 边缘误差。合成测试图跨越 tile 边界处无接缝（`docs/poc/cache/seam_check.png`）。
- 输出尺寸：4× 放大时 720p → 5120×2880；`--skip-sr` 可单测补帧。

| 测试 | 输入 → 输出 | 耗时 |
|---|---|---|
| 超分冒烟 | 2 帧 720p → 2 帧 5K | 2.28s（超分 2.10s，含首帧算子编译） |
| 补帧+超分冒烟 | 2 帧 → 3 帧 @60fps | 4.03s（超分 3.04s、RIFE 0.78s 含首帧编译） |
| **完整 3 秒 720p30 测试片** | **90 帧 → 179 帧 5120×2880@60fps，2.98s，5.7MB** | **158.2s**（超分 152.5s、RIFE 3.5s、其它 2.3s） |
| 仅补帧（2 秒含硬切 720p30） | 60 帧 → 119 帧 @60fps | 2.62s（RIFE 2.41s ≈ 41.6ms/帧，含 pad 与拷贝） |

- 完整片有效速度：超分 0.85s/输出帧（6 tiles ≈ 142ms/tile，含输入转换与写回）；若按 ncnn 的 188ms/tile 折算约 1.13s/帧，DML+fp16 路径更快。
- POC 明确没做（P1 范围）：音频/字幕直通、多线程流水重叠（解码/GPU/编码）、暂停取消、多分辨率 tile 统一、OOM 降档、日志落盘。

## 5. 对 P1 的直接输入

1. 模型以 fp16 ONNX 为默认产物，权重与导出脚本入 `models/` + 校验 sha256。
2. 适配器选择：需要枚举 DXGI 适配器并默认选独显（本机 device 0=3080；不能假设所有机器都如此）。
3. RIFE 入口统一做 64 对齐 pad + 切镜守卫；阈值算法 P1 校准。
4. 性能优化点（按收益排序）：tile 输入/输出缓冲复用（省 ~25%）、解码/推理/编码三线程流水重叠、RIFE 与 SR 共享同一 worker 队列。
5. 权重来源合规：RIFE 现用 HF 镜像，发布前替换为官方 `hzwer/Practical-RIFE` 来源并复核许可；ESRGAN 为官方 release。
6. 仍未验证：其余 7 个模型（OpenProteus、Nomos8k-SPAN、AnimeJaNai、DeH264、DRUNet、x4plus、RIFE 4.22-lite）导出；Tauri 的 MSVC/GNU 构建链。

## 6. 复现命令（Git Bash）

```bash
export PATH="/d/tools/w64devkit/w64devkit/bin:/c/Users/zxc/.cargo/bin:$PATH"
C="D:/AI-project/10VideoEnhancer/docs/poc/cache"; P="D:/AI-project/10VideoEnhancer/scripts/poc"
FF="/c/Users/zxc/AppData/Local/REAL-Video-Enhancer/bin/ffmpeg.exe"

# 导出模型（需 torch CPU）
python $P/export_esrgan_onnx.py $C/RealESRGAN_x4plus_anime_6B.pth $C/esrgan_x4plus_anime.onnx
python $P/convert_fp16.py $C/esrgan_x4plus_anime.onnx $C/esrgan_x4plus_anime_fp16.onnx
python $P/export_rife_onnx.py $C/rife $C/rife/rife426.onnx

# 构建 POC（3 个二进制：ort-poc / rife / pipe）
cd D:/AI-project/10VideoEnhancer/spikes/ort-poc && cargo +stable-x86_64-pc-windows-gnu build --release

# 对照与基准
python $P/check_esrgan_parity.py $C/RealESRGAN_x4plus_anime_6B.pth $C/in_512.ppm $C/out_rust.ppm
python $P/bench_dml_esrgan.py $C/esrgan_x4plus_anime_fp16.onnx $C/in_512.ppm $C/dml_fp16.ppm 0 8
python $P/bench_ncnn_esrgan.py "C:/Users/zxc/AppData/Local/REAL-Video-Enhancer/models/realesrgan-x4plus-anime/realesrgan-x4plus-anime" $C/in_512.ppm $C/out_ncnn_512.ppm 10
python $P/pad_ppm.py $C/rife_a_720p.ppm $C/rife_a_pad.ppm 1280 768
PATH="$C/ort-runtime:$PATH" ./target/release/rife.exe $C/ort-runtime/onnxruntime.dll $C/rife/rife426.onnx $C/rife_a_pad.ppm $C/rife_b_pad.ppm $C/rife_out_pad.ppm 3
python $P/check_rife_parity.py $C/rife $C/rife_a_pad.ppm $C/rife_b_pad.ppm $C/rife_out_pad.ppm

# 端到端
PATH="$C/ort-runtime:$PATH" ./target/release/pipe.exe $C/ort-runtime/onnxruntime.dll $C/esrgan_x4plus_anime_fp16.onnx \
  $C/sample_720p30.mp4 $C/pipe_full_sr_rife.mp4 --rife $C/rife/rife426.onnx --ffmpeg "$FF" --preset veryfast --crf 20
```

## 7. 产物清单

| 路径 | 说明 |
|---|---|
| `scripts/poc/export_esrgan_onnx.py` / `check_esrgan_parity.py` | ESRGAN 导出与 PyTorch 对照 |
| `scripts/poc/convert_fp16.py` / `bench_dml_esrgan.py` | fp16 转换、DML EP 基准 |
| `scripts/poc/bench_ncnn_esrgan.py` | 上游 ncnn-vulkan 基准（复刻上游设置） |
| `scripts/poc/export_rife_onnx.py` / `check_rife_parity.py` / `pad_ppm.py` / `rife_warp.py` | RIFE 导出、对照、pad 工具、动态 warp 实现 |
| `spikes/ort-poc/src/main.rs`（bin `ort-poc`） | ESRGAN DirectML 单帧/测速 |
| `spikes/ort-poc/src/bin/rife.rs` | RIFE DirectML 插帧/测速 |
| `spikes/ort-poc/src/bin/pipe.rs` | 最小端到端管线（解码 → [RIFE+切镜] → 分块超分 → 编码） |
| `docs/poc/cache/`（gitignored） | 权重、ONNX、ort-runtime、测试片、对照帧、`cut_*.png`、`seam_check.png` |
