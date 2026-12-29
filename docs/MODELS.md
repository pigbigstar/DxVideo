# 模型清单 · MODELS

> 状态图例：`待验证` = 尚未导出 ONNX / 未测；`已验证` = 导出并做 PyTorch 数值对照与 DirectML 实测；`已移除` = v0.4 起不再内置。
> **`models/catalog.json` 是实现与界面读取的唯一数据源**，本文件是说明与决策记录；任何增删改两边同步并写进 commit。

## 1. 最终内置 6 个模型（v0.4.0）

选型原则：**完全开源可再分发（无需联系作者）+ 角色不重复 + 视频场景优先（快、稳、许可干净）**。
全部许可为 CC BY 4.0 / MIT / BSD-3-Clause，均可商用与再分发（CC BY 4.0 在 NOTICE 署名）。

### 超分 / 修复（5 个）

| # | id | 中文名（界面） | 原模型名 | 倍率 | 架构 | 许可 | 实测（DirectML，512 tile） |
|---|---|---|---|---|---|---|---|
| 1 | `nomosuni-2x` | 实拍通用 2× 放大 | 2x-NomosUni_span_multijpg（Helaman） | 2× | SPAN | CC BY 4.0 | 16.1ms（62.1 tiles/s）；PSNR 57.07dB；0.8MB |
| 2 | `span-4x-nomos8k` | 实拍精修 4× 放大 | 4x-Nomos8k SPAN（Philip Hofmann） | 4× | SPAN | CC BY 4.0 | 23.6ms（43.9 tiles/s）；PSNR 59.8dB；0.9MB |
| 3 | `modernspanimation-2x` | 动漫视频 2× 放大 | 2x-ModernSpanimationV1（TNTwise） | 2× | SPAN | MIT | 20.3ms（49.2 tiles/s）；PSNR 57.23dB；1.5MB |
| 4 | `esrgan-x4plus-anime` | 动漫插画 4× 放大 | Real-ESRGAN x4plus anime 6B | 4× | RRDB | BSD-3-Clause | 119.6ms（8.4 tiles/s）；PSNR 57.5dB vs fp32；9.7MB；较慢 |
| 5 | `deh264` | 去压缩块 1× | 1x-DeH264 RealPLKSR（Philip Hofmann） | 1× | PLKSR | CC BY 4.0 | 155ms（6.5 tiles/s）；PSNR 54.2dB；15.1MB |

### 补帧（1 个）

| # | id | 中文名（界面） | 原模型名 | 架构 | 许可 | 实测 |
|---|---|---|---|---|---|---|
| 6 | `rife-4.26` | 流畅补帧（质量优先） | RIFE 4.26 | IFNet | MIT（hzwer/Practical-RIFE 官方源） | 1280×768 29.0ms/帧；PSNR 100.28dB；输入须 64 对齐 |

> `rife-4.22-lite` 实测 26.8ms/帧，与 4.26 的 29.0ms/帧几乎无差，已移除。

## 2. 映射到三张卡片

| 卡片 | 自动推荐（`suggest_upscale_model`） | 可选模型 | 输出 |
|---|---|---|---|
| 高清放大（实拍） | `nomosuni-2x` | 2× 通用 / 4× 精修 / 1× 去块 | 2×（720p→1440p）或 4×（超限自动超采样到 2×） |
| 高清放大（动漫） | `modernspanimation-2x` | 2× 视频 / 4× 插画（较慢） | 2× / 4× |
| 补帧 | `rife-4.26` | 仅此一个 | 2 倍帧率（30→60、24→48；≥50 帧不推荐） |
| 一起做 | 按内容选模型 + `rife-4.26` | 同上 | 先补帧再放大（放大后可超采样） |

## 3. 超采样（4× 模型缩到 2×）

- 原因：RTX 30 系 H.264 NVENC 最长边上限 **4096**；720p×4 = 5120×2880 会让编码器直接报 `No capable devices found`（1080p×4 = 3840×2160 刚好能过）。
- 做法：模型仍按 4× 推理出细节，引擎在送编码器前用 **Lanczos3**（整数倍率、可分离、按行并行，`crates/engine/src/downscale.rs`）缩到目标倍率；输出 2560×1440，编码器不再超限，画面比原生 2× 更干净。耗时按 4× 模型算。
- 规则：目标倍率 = 模型倍率 ÷ 2^k 中不超过 4096 的最大值（4×→2×、2×→1×）；界面「输出倍率」默认自动，也可手动选「4× 直出 / 2× 超采样 / 1× 超采样」；仍超限时开始前拦住并用中文提示。

## 4. 来源与哈希（v0.4.0）

| 模型 | 上游来源 | pth / 权重 sha256 | ONNX 文件 / sha256 | 导出 |
|---|---|---|---|---|
| `nomosuni-2x` | OpenModelDB 2x-NomosUni_span_multijpg（Helaman，2023-12，Google Drive `1PCYo-4R6MgM-cXAsTuMO-tH4tEcO8A8P`） | `e881027d4b6505c4cbbbfdda6405657cf535844aea4b9804526f4a3428363d3a`（8,953,674 字节） | `nomosuni2x_fp16.onnx`，840,322 字节，`0c5b84cd7b432dde4390340de426580fb78786ee8054f1f35283f67fd9046dfa` | `export_spandrel_onnx.py` → `convert_fp16.py`（fp16 内部、fp32 IO） |
| `span-4x-nomos8k` | HF `Phips/4xNomosUni_span_multijpg`（Philip Hofmann） | — | `span4x_fp16.onnx`，871,503 字节，`95c3fe5dd8a31d7583720db7ddc76806c7e9fa6530716cb51ddc93c60e74942d` | 沿用 P0/P1 |
| `modernspanimation-2x` | GitHub `TNTwise/Models` release `2x_ModernSpanimationV1` | `bc6ca08ab1eeb9884a5c43c025eda97a5aa9ccfaa567734f426aedf55cf78327`（15,830,922 字节） | `modernspan2x_fp16.onnx`，1,472,577 字节，`761064300a554819c63be88733e10c950a48a14958f130be88c4a584c22caa9f` | 同上 |
| `esrgan-x4plus-anime` | xinntao/Real-ESRGAN v0.2.2.4 `RealESRGAN_x4plus_anime_6B.pth` | `f872d837…5e99da` | `esrgan_x4plus_anime_fp16.onnx`，9,717,174 字节，`5ad58be2e16797db32a287e427d5b3910d66853c020c214d4df048a984dc46f1` | 沿用 P0 |
| `deh264` | HF `Phips/1xDeH264_realplksr`（CC BY 4.0） | — | `deh264_fp16.onnx`，15,092,090 字节，`3704a9f2fbd4ecaa2bc043069a0190f02b47921f3a273df111c2e38e9759caf8` | 沿用 P0 |
| `rife-4.26` | `hzwer/Practical-RIFE` 官方 4.26 权重（Google Drive `1gViYvvQrtETBgU1w8axZSsr7YUuw31uy`） | `flownet.pkl` `45c7f74156704769dc9f85cfcaf8552e1e926f9399dcfa3a553dee88fac6f53f`（与旧镜像一致） | `rife/rife426.onnx`，22,786,858 字节，`577beda35445a576307747adad0a8965d28ac6bd6f56b8202ee3f5124eb31088`（官方源重导出，逐字节一致） | `export_rife_onnx.py` |

> 两条经验：ESRGAN 先转 fp16 再上 DirectML（速度 +58%）；RIFE 动态 warp 需要 `scripts/poc/rife_warp.py` 重写（原版 `warplayer` 会把尺寸固化），管线对边缘复制 pad 后裁回。
> 导入命令：`dxvideo-cli models import <模型id> <onnx文件>`（校验 sha256 后原子落盘）。

## 5. v0.4 移除的 5 个模型及原因

| 模型 | 原因 |
|---|---|
| `realesrgan-x4plus` | 旧 RRDB 写实 4×，实测 378.3ms/块，比 SPAN 4×（23.6ms）慢约 16 倍，720p 每帧约 2.3s；GAN 塑料感；由 `span-4x-nomos8k` 接替，720p 自动超采样到 2× |
| `openproteus-2x` | 发布页未声明许可，不适合公开分发；由 `nomosuni-2x`（CC BY 4.0）接替 |
| `animejanai-v3-sharp-2x` | CC BY-NC-SA 4.0（非商用）；由 `modernspanimation-2x`（MIT）接替 |
| `drunet` | 130MB 纯降噪，体积占一半，干净视频用不上；界面精简 |
| `rife-4.22-lite` | 26.8ms/帧 vs 4.26 的 29.0ms/帧，3080 上没有意义 |

## 6. 待办

- [x] v0.4 模型替换：`nomosuni-2x`、`modernspanimation-2x` 导出 ONNX fp16 并数值对照；RIFE 4.26 官方源复核；catalog / NOTICE / 预设 / 推荐 / e2e 全部同步
- [ ] 为已验证模型准备公开下载地址（`download_url`），让 `models fetch` 与界面引导下载可用
- [ ] 备选（均 CC BY 4.0，未内置）：`2xHFA2kSPAN`、`2xHFA2kAVCOmniSR`、`2xHFA2kAVCSRFormer_light`、`2xHFA2kShallowESRGAN`；**不可用（NC）**：`2x-AnimeUp`、`2x-AniScale`、`Ani4K v2`、`2x-AnimeSharpV4`
