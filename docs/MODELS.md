# 模型清单 · MODELS

> 状态图例：`待验证` = 尚未导出 ONNX / 未测；`已验证` = P0 对比通过；`已淘汰` = 替换掉。
> 任何增删改都要更新本文件与 `models/catalog.json`，并在 commit 里说明原因。

## 1. 首版 9 个模型（精选，不做导入）

选型原则：**角色不重复 + 每类里取公认最好的之一 + ONNX 可导出**。

### 超分 / 修复（7 个）

| # | 角色 | 上游来源（RVE 名称） | 输入→输出 | 架构 | 速度档 | 状态 |
|---|---|---|---|---|---|---|
| 1 | 真人 / 实拍 4× 通用 | Real-ESRGAN x4plus | 4× | RRDB | 中 | 待验证 |
| 2 | 动漫 / 插画 4× 经典 | Real-ESRGAN x4plus-anime | 4× | RRDB | 快 | 已验证（ONNX fp16，512 tile 119.6ms，PSNR 57.5dB vs fp32 / 92.4dB vs torch） |
| 3 | 真人 / 低质片 2× 高画质 | 2x-OpenProteus (SiroSky) | 2× | — | 慢 | 待验证 |
| 4 | 真人 / 实拍 4× 快速 | 4x-Nomos8k-SPAN | 4× | SPAN | 快 | 待验证 |
| 5 | 动漫 2× 锐利轻量 | 2x-AnimeJaNai V3 Sharp | 2× | Compact/SRVGG | 很快 | 待验证 |
| 6 | 低码率去块（轻度放大） | DeH264 (1x, RealPLKSR) | 1× | PLKSR | 中 | 待验证 |
| 7 | 通用降噪 | DRUNet | 1× | UNet | 中 | 待验证 |

### 补帧（2 个）

| # | 角色 | 上游来源 | 架构 | 速度档 | 状态 |
|---|---|---|---|---|---|
| 8 | 补帧 · 质量优先 / 通用 | RIFE 4.26 | IFNet | 中 | 已验证（1280×768 29.0ms/帧，PSNR 100.28dB；**输入须 64 对齐**，切镜需守卫） |
| 9 | 补帧 · 速度优先 / 轻量 | RIFE 4.22-lite | IFNet | 快 | 待验证 |

## 2. 映射到三张卡片

| 卡片 | 超分 / 修复 | 补帧 | 输出 |
|---|---|---|---|
| 更清楚（动漫） | #5 →（不够大时）#2 | — | 目标 1080p 或 2 倍 |
| 更清楚（真人） | #4 或 #1；低清老片 #3 | — | 目标 1080p 或 2 倍 |
| 更流畅（通用） | — | #8；慢机器 #9 | 2 倍帧率（最高到 60） |
| 两个都要 | 按内容选 | #8 / #9 | 先超分再补帧 |
| 高级：救老片 | #6 → #7 → #1/#4 | 可选 | 用户自选 |

> 精确参数（crf、质量档、tile）在 catalog 与预设里，不写死在代码。

## 3. 许可与来源（分发前必须逐项核对）

- 每个模型的权重许可证不同（部分作者限制商用）。**发布前**在 `models/catalog.json` 增加 `license` 字段并在 README 的 NOTICE 区列出；无法确认许可的模型不随发行版下载。
- 架构/权重来源：xinntao/Real-ESRGAN、chenyilun/OpenProteus、Philip Hofmann (Nomos8k / OpenModelDB)、the-database (AnimeJaNai)、hzwer/Practical-RIFE 等，具体以 POC 时实际下载页为准记录到 `docs/poc/`。

## 4. 不做（首版）与原因

GMFSS / IFRNet / AnimeSR / TSPAN / GIMM：PyTorch 专属实现、ONNX 导出链路复杂或收益不明显。
用户自定义 `.pth` 导入：需要解任意网络结构，违背“首版可控”。

## 5. P0 已验证的两个模型（来源与哈希）

| 模型 | 来源 | 本地文件 / sha256 |
|---|---|---|
| Real-ESRGAN x4plus-anime | GitHub xinntao/Real-ESRGAN release v0.2.2.4 `RealESRGAN_x4plus_anime_6B.pth` | pth `f872d837…5e99da`；导出 fp16 ONNX 9.3MB `5ad58be2…dc46f1` |
| RIFE 4.26 | HF `lopi999/rife_v4.26`（`IFNet_HDv3.py` + `flownet.pkl`） | pkl 24.6MB `45c7f741…6f53f`；导出 ONNX 22.8MB `577beda3…4eb31088` |

> RIFE 现用 HF 镜像权重，**发布前**替换为官方 `hzwer/Practical-RIFE` 来源并复核许可与哈希。
> 两条经验：ESRGAN 先转 fp16 再上 DirectML（速度 +58%）；RIFE 要求 H/W 为 64 的倍数，管线做边缘复制 pad 后裁回。

## 6. 待办（P1 内完成）

- [ ] 其余 7 个模型：固定下载地址 + sha256，逐个导出 ONNX 并验证（数值 + 速度 + 显存）
- [ ] 回填 catalog：`scale / tile / fp16 / license / source / sha256`
