# 模型清单 · MODELS

> 状态图例：`待验证` = 尚未导出 ONNX / 未测；`已验证` = 导出并做数值对照与 DirectML 实测；`已移除` = 不再内置。
> **`models/catalog.json` 是实现与界面读取的唯一数据源**，本文件是说明与决策记录；任何增删改两边同步并写进 commit。

## 1. 最终内置 5 个模型（v0.8.1）

选型原则：**画质优先（用户主看 3D CG / 动漫，也兼顾实拍）+ 角色不重复 + 全部免费可再分发**。
v0.7 重新做了实拍 / 3D CG / 2D 动漫三类内容的 DirectML 实测（方法见 §3），把 4 个超分模型收敛为「实拍快速 / 实拍精修 / 动漫与 3D 主力 / 纯 2D 动漫精修」各一个。

### 超分 / 修复（4 个）

| # | id | 中文名（界面） | 原模型名 | 倍率 | 架构 | 体积 | 许可 | 实测（RTX 3080，DirectML，512 tile） |
|---|---|---|---|---|---|---|---|---|
| 1 | `nomosuni-2x` | 实拍快速 2× 放大 | 2x-NomosUni_span_multijpg（Helaman） | 2× | SPAN | 0.84MB | CC BY 4.0 | 512 输入块约 22ms（6 块）；720p→1440p 约 0.13s/帧；PSNR 59.3dB（vs fp32 基线） |
| 2 | `realplksr-webphoto-4x` | 实拍精修 4× 放大（较慢） | 4xNomosWebPhoto_RealPLKSR（Philip Hofmann） | 4× | RealPLKSR | 15.2MB | CC BY 4.0 | 512 输入块约 0.39s（pad 48，6 块）；720p 4× 单帧约 2.3–3s（与 v0.7 的 2–4s 一致）；PSNR 58.9dB；实拍皮肤/睫毛/发丝/颗粒最真实 |
| 3 | `animevideov3-4x` | 动漫与 3D 4× 放大 | Real-ESRGAN realesr-animevideov3 | 4× | SRVGG | 1.25MB（+ 2× 变体 1.26MB） | BSD-3-Clause | 固定 512 输入，约 21ms/块（2× 变体约 19ms/块）；720p→1440p（6 块）约 0.12s/帧；PSNR 59.3dB；3D 与 2D 均为第一 |
| 4 | `animejanai-v3-sharp-2x` | 动漫锐利 2× 放大（非商用） | 2x-AnimeJaNai V3 Sharp（Compact 430k） | 2× | Compact | 1.22MB | CC BY-NC-SA 4.0（**非商用**） | 512 输入块约 16ms（6 块）；720p→1440p 约 0.1s/帧；PSNR 59.1dB；2D 动漫 2× 第一 |

### 补帧（1 个）

| # | id | 中文名（界面） | 原模型名 | 架构 | 许可 | 实测 |
|---|---|---|---|---|---|---|
| 5 | `rife-4.26` | 流畅补帧（质量优先） | RIFE 4.26 | IFNet | MIT（hzwer/Practical-RIFE 官方源） | 720p 单对约 15–17ms（120 帧 30→60 约 2.9s）；PSNR 60.1dB（u8 输出）；输入须 64 对齐 |

> v0.8.0 起模型文件统一为「权重 fp16 存储 + fp32 计算 + 尾部 uint8 NHWC 输出」：权重只以 fp16 存储（模型体积约减半），ORT 优化器把 Cast 折叠后仍按 fp32 计算，精度与 fp32 基线相差约 PSNR 59–60dB（肉眼无差）；量化/转置已融合进 ONNX 尾部，推理层直接输出 u8 NHWC 并 memcpy 贴块。v0.8.1 起不再使用 DirectML 图捕获（实测对内置模型无加速，且绑定主机内存时不会刷新输入/输出数据），统一走标准 DirectML 会话；上表是修复后的真实单块耗时（512×512 输入块，RTX 3080）。
> 合计约 31MB（原 57MB）。`animejanai-v3-sharp-2x` 是唯一的非商用许可模型（CC BY-NC-SA 4.0），仅因项目**免费开源分发**而可用；若项目商业化需移除它（其余 4 个均可商用）。`rife-4.22-lite` 与 4.26 速度几乎无差，不内置。

## 2. 映射到三张卡片 / 场景

| 场景 | 推荐模型（`suggest_upscale_model`） | 可选模型 | 输出 |
|---|---|---|---|
| 实拍（自动 / `--content live`） | `nomosuni-2x`（快速档） | 精修选 `realplksr-webphoto-4x`（4×，超限自动超采样到 2×） | 2×（720p→1440p）/ 4× |
| 动漫 · 3D 动画（`--content anime`） | `animevideov3-4x` | 纯 2D 动漫 2× 精修选 `animejanai-v3-sharp-2x` | 4×（720p 自动超采样到 2×，2560×1440）/ 2× |
| 补帧 | `rife-4.26` | 仅此一个 | 2 倍帧率（30→60、24→48；≥50 帧不推荐） |
| 一起做 | 按内容选模型 + `rife-4.26` | 同上 | 先补帧再放大（放大后可超采样） |

> 界面下拉框直接列出 4 个超分模型（附原模型名），「自动」= `nomosuni-2x`（内容未知时最稳的默认）。

## 3. 选型实测（v0.7，RTX 3080 10GB，ONNX Runtime 1.24.4 DirectML）

方法：3D 素材 3 帧（Big Buck Bunny 2 帧、Sintel 1 帧，原 1280×720 / 1280×512 经 libx264 CRF24 退化到 640×360 作 2× 目标、320×180 作 4× 目标）；2D 动漫 5 图经 JPEG q88 降采样（4× 目标取其中 3 图）；指标为与未退化原图的 PSNR / SSIM（灰度 11×11 σ1.5），不含猫图（原图与退化版构图不一致）。表格为同条件对比：

| 模型 | 3D CG（4×） | 2D 动漫（4×） | 3D CG（2× 目标） | 2D 动漫（2× 目标） |
|---|---|---|---|---|
| `animevideov3-4x` | **30.16 / 0.9028** | **27.72 / 0.8832** | 33.52 / 0.940（4×→2× 超采样） | 31.59 / 0.940（4×→2× 超采样） |
| `realplksr-webphoto-4x` | 28.95 / 0.8664 | 26.08 / 0.8120 | — | — |
| `animejanai-v3-sharp-2x` | — | — | 33.31 / 0.9367 | **34.21 / 0.9494** |
| `nomosuni-2x` | — | — | 31.62 / 0.9245 | 31.49 / 0.9358 |
| 参考：SPAN 4× nomos8k（旧） | 28.82 / 0.8875 | 27.56 / 0.8694 | — | — |
| 参考：ESRGAN x4plus-anime 6B（旧） | 29.24 / 0.8928 | 24.44 / 0.8389 | — | — |
| 参考：Real-CUGAN 2× conservative | 29.37 / 0.8993（4×） | 25.74 / 0.8619（4×） | 33.03 / 0.9387 | 30.17 / 0.9299 |
| 参考：waifu2x cunet n1（cunet n0） | — | — | 34.17 / 0.9443 | 36.69 / 0.9629 |

实拍人像（2 张 720p，退化到 320×180→4× 对比原图）：`realplksr-webphoto-4x` 皮肤、睫毛、发丝细节与胶片颗粒最自然，`animevideov3-4x` 偏平滑塑料感（其 PSNR 反而更高，故实拍不看 PSNR 看观感）。

未选入的候选与原因：

| 候选 | 原因 |
|---|---|
| Real-CUGAN（MIT） | 2D 线条视觉最好、3D 也强，但官方 ONNX 及重导出的固定 512 / 去内嵌 Pad 版在 DirectML 上输出均损坏（CPU 正常）；CPU 720p 约 3.37s/帧，不适合整段视频 |
| waifu2x-ncnn-vulkan（MIT） | PSNR 最高但视觉偏软（线条被磨平）、原生仅 2×、需内置 ncnn+Vulkan 运行时；其 ONNX 在 DML 上输出全零 |
| MoSR / DAT2 Nomos2 hq | H.264 压缩源上放大出块、太慢（1.6~19.8s/帧） |
| ESRGAN x4plus（通用 64MB 级） | 比 animevideov3-4x 在 3D 上低 0.3dB、2D 低 1.3dB，体积大 20 倍 |

## 4. 来源与哈希（v0.8.1，模型文件同 v0.8.0）

| 模型 | 上游来源 | ONNX 文件 / 字节数 / sha256 | 说明 |
|---|---|---|---|
| `nomosuni-2x` | OpenModelDB 2x-NomosUni_span_multijpg（Helaman，SPAN） | `nomosuni2x_fp16_u8.onnx`，839,678 字节，`4e02a007a295d015dbeb8299d6d914df932ee71f6e0200af37bcaa0ae7967a3d` | 权重 fp16 存储 + fp32 计算 + u8 NHWC 输出（原 fp16 模型 `nomosuni2x_fp16.onnx` 已由 catalog 替换） |
| `realplksr-webphoto-4x` | HF `kortique/photoview-ai-models` → `permissive/4xNomosWebPhoto_RealPLKSR.onnx`（Phips/4xNomosWebPhoto_RealPLKSR，RealPLKSR，fp32） | `realplksr_webphoto_fp16_u8.onnx`，15,163,409 字节，`8aa669430d23d4c0b5ac2a391c7c2e13586ad766aa3d46630cf9c7ea59910bfb` | 权重 fp16 存储 + fp32 计算 + u8 NHWC 输出（动态 H/W，tile_pad 48）；原 fp32 文件 29.9MB |
| `animevideov3-4x` | xinntao/Real-ESRGAN `realesr-animevideov3.pth` → HF `Tomoali/realesr-animevideov3-onnx` `animevideov3_nchw_512x512_fp32.onnx` | `animevideov3_512_fp16_u8.onnx`，1,254,648 字节，`83867dee362df54db1e0f11c4b0b371910d4f8c1a1f7bf7d21d8b715ac1ad5f7` | 权重 fp16 存储 + fp32 计算 + u8 NHWC 输出；固定 `1×3×512×512`，tile 必须 512 |
| `animevideov3-4x`（2× 变体） | 同上（无新增权重来源） | `animevideov3_512_fp16_u8_ds2.onnx`，1,255,478 字节，`324bf0b2cb16450bcc4a4b5ba960bce4d463be758624271890c716d1438893f5` | 尾部追加 Lanczos3 2× 降采样（Pad+Conv），输出 2× 而非 4×；`out_scale=2` 时由 catalog `variants["2"]` 自动选用 |
| `animejanai-v3-sharp-2x` | the-database/AnimeJaNai V3 Sharp（`2x_AnimeJaNai_HD_V3_Sharp1_Compact_430k.pth`；权重取自 styler00dollar/VSGAN-tensorrt-docker models release） | `animejanai_sharp2x_fp16_u8.onnx`，1,218,285 字节，`b0afa52796c1263896236a990e86e01c0f8a2472a6fe51e2756d0763e1894e8b` | 权重 fp16 存储 + fp32 计算 + u8 NHWC 输出 |
| `rife-4.26` | `hzwer/Practical-RIFE` 官方 4.26 权重（Google Drive `1gViYvvQrtETBgU1w8axZSsr7YUuw31uy`，`flownet.pkl` `45c7f741…6f53f`） | `rife/rife426_fp16w_u8.onnx`，11,481,521 字节，`1b8d32f0f67d519b962fc3177a1af3cc49c2b977b71e7aef090878e9b36ac5e8` | 权重 fp16 存储 + fp32 计算 + u8 NHWC 输出（输入 `img0/img1/timestep`，动态 n/h/w 走维度覆盖） |

> 导入命令：`dxvideo-cli models import <模型id> <onnx文件>`（校验 sha256 后原子落盘）。开发缓存放 `docs/poc/cache/`（gitignored）；打包脚本 `scripts/package.sh` 只拷贝 catalog 中 verified 模型的 `file`。

## 5. v0.7 移除的模型及原因

| 模型 | 原因 |
|---|---|
| `modernspanimation-2x` | 2D 动漫 2× 不如 `animejanai-v3-sharp-2x`（31.49 vs 34.21），4× 需求由 `animevideov3-4x` 覆盖 |
| `esrgan-x4plus-anime` | 3D 29.24 / 2D 24.44 均为旧模型中最弱，易过锐改画风；由 `animevideov3-4x` 取代 |
| `span-4x-nomos8k` | 只做「快而平的 4×」；实拍精修改由 `realplksr-webphoto-4x`（画质），2× 需求由 `nomosuni-2x` 覆盖 |
| `deh264` | 1× 去块；已取消「只修不放大」档（4× 模型可选 1× / 2× 超采样输出），精简模型数 |

更早移除（v0.4）：`realesrgan-x4plus`（378ms/块，慢 16 倍、塑料感）、`openproteus-2x`（未声明许可）、`drunet`（130MB 纯降噪）、`rife-4.22-lite`（26.8ms vs 29.0ms）、以及当时因非商用许可移除的 `animejanai-v3-sharp-2x`（v0.7 因项目免费开源而加回）。

## 6. 超采样（4× 模型缩到 2×）

- 原因：RTX 30 系 H.264 NVENC 最长边上限 **4096**；720p×4 = 5120×2880 会让编码器直接报 `No capable devices found`（1080p×4 = 3840×2160 刚好能过）。
- 做法：模型仍按 4× 推理出细节，再缩到目标倍率；输出 2560×1440，编码器不再超限，画面比原生 2× 更干净。v0.8 起 `animevideov3-4x` 的 2× 目标直接选用自带 2× 尾部（Lanczos3 下采样已融合进 ONNX）的 `_ds2` 变体，省掉 4× 输出回传与 CPU 缩放；其余情况（如 `nomosuni-2x` 的 1× 输出，未附带变体）回退到引擎 CPU **Lanczos3**（整数倍率、可分离、按行并行，`crates/engine/src/downscale.rs`）缩放。
- 规则：目标倍率 = 模型倍率 ÷ 2^k 中不超过 4096 的最大值（4×→2×、2×→1×）；界面「输出倍率」默认自动，也可手动选「4× 直出 / 2× 超采样 / 1× 超采样」；仍超限时开始前拦住并用中文提示。

## 7. 待办

- [x] v0.7 模型替换：catalog / NOTICE / 预设 / 推荐 / 前端标签 / e2e / 文档全部同步
- [ ] 为已验证模型准备公开下载地址（`download_url`），让 `models fetch` 与界面引导下载可用
- [ ] 备选（均 CC BY 4.0，未内置）：`2xHFA2kSPAN`、`2xHFA2kAVCOmniSR`、`2xHFA2kAVCSRFormer_light`、`2xHFA2kShallowESRGAN`；**不可用（NC）**：`2x-AnimeUp`、`2x-AniScale`、`Ani4K v2`、`2x-AnimeSharpV4`
