# 模型清单 · MODELS

> 状态图例：`待验证` = 尚未导出 ONNX / 未测；`已验证` = P0/P1 导出并对比通过；`已淘汰` = 替换掉。
> **`models/catalog.json` 是实现与界面读取的唯一数据源**，本文件是说明与决策记录；任何增删改两边同步并写进 commit。

## 1. 首版 9 个模型（精选，不做导入）

选型原则：**角色不重复 + 每类里取公认最好的之一 + ONNX 可导出**。

### 超分 / 修复（7 个）

| # | 角色 | 上游来源（RVE 名称） | 输入→输出 | 架构 | 速度档 | 状态 |
|---|---|---|---|---|---|---|
| 1 | 真人 / 实拍 4× 通用 | Real-ESRGAN x4plus | 4× | RRDB | 慢 | 已验证（ONNX fp16，36.3MB；PyTorch 对照 120dB；DirectML 512 tile **378.3ms**） |
| 2 | 动漫 / 插画 4× 经典 | Real-ESRGAN x4plus-anime | 4× | RRDB | 快 | 已验证（ONNX fp16，9.3MB，512 tile **119.6ms**，PSNR 57.5dB vs fp32 / 92.4dB vs torch） |
| 3 | 真人 / 实拍高画质 2×（忠实还原） | 2x-OpenProteus (SiroSky) | 2× | Compact (SRVGG) | 很快 | 已验证（ONNX fp16，1.2MB；DirectML 512 tile **14.9ms / 67 tiles/s**；PyTorch 对照 PSNR 63.2dB） |
| 4 | 真人 / 实拍 4× 快速 | 4x-Nomos8k-SPAN | 4× | SPAN | 快 | 已验证（ONNX fp16，0.9MB；DirectML 512 tile **23.6ms / 43.9 tiles/s**；PyTorch 对照 PSNR 59.8dB） |
| 5 | 动漫 2× 锐利轻量 | 2x-AnimeJaNai V3 Sharp | 2× | Compact/SRVGG | 很快 | 已验证（ONNX fp16，1.2MB；DirectML 512 tile **14.9ms / 67 tiles/s**；PyTorch 对照 PSNR 66.95dB） |
| 6 | 低码率去块（轻度放大） | DeH264 (1x, RealPLKSR) | 1× | PLKSR | 中 | 已验证（ONNX fp16，15.1MB；DirectML 512 tile **155ms**；PyTorch 对照 PSNR 54.2dB；1× 保持原尺寸） |
| 7 | 通用降噪 | DRUNet | 1× | UNet | 中 | 已验证（ONNX fp32，130.6MB；DirectML 512 tile **43.3ms**；PyTorch 对照 PSNR 95.95dB；固定噪声水平 15/255；fp16 转换失败保留 fp32） |

### 补帧（2 个）

| # | 角色 | 上游来源 | 架构 | 速度档 | 状态 |
|---|---|---|---|---|---|
| 8 | 补帧 · 质量优先 / 通用 | RIFE 4.26 | IFNet | 中 | 已验证（ONNX 21.7MB，1280×768 **29.0ms/帧**，PSNR 100.28dB；**输入须 64 对齐**，切镜需守卫） |
| 9 | 补帧 · 速度优先 / 轻量 | RIFE 4.22-lite | IFNet（4 IFBlock） | 快 | 已验证（ONNX 19.6MB；1280×768 **26.8ms/帧**，4.26 为 29.0ms；PyTorch 对照 PSNR 101.37dB；输入须 64 对齐） |

## 2. 映射到三张卡片

| 卡片 | 超分 / 修复 | 补帧 | 输出 |
|---|---|---|---|
| 更清楚（动漫） | #2（当前，动漫 4×）；#5（动漫锐利 2×） | — | 4×（#2）或 2×（#5） |
| 更清楚（真人） | #1（当前，`--content live`，4×）；#4（快速 4×）；#3（高画质 2×，忠实还原） | — | 4×（#1/#4）或 2×（#3） |
| 更流畅（通用） | — | #8（当前）；慢机器 #9 | 2 倍帧率（30→60、24→48；≥50 帧不推荐） |
| 两个都要 | 按内容选 | #8 / #9 | 先超分再补帧 |
| 高级：救老片 | #6（去压缩块）→ #7（降噪）→ #1/#4 | 可选 | 保持原大小，再到 4× |

> 精确参数（crf、质量档、tile）在 catalog 与预设里，不写死在代码。

## 3. 许可与来源（分发前必须逐项核对）

- 每个模型的权重许可证不同（部分作者限制商用）。**发布前**在 `models/catalog.json` 增加 `license` 字段并在 README 的 NOTICE 区列出；无法确认许可的模型不随发行版下载。
- 架构/权重来源：xinntao/Real-ESRGAN、chenyilun/OpenProteus、Philip Hofmann (Nomos8k / OpenModelDB)、the-database (AnimeJaNai)、hzwer/Practical-RIFE 等，具体以 POC 时实际下载页为准记录到 `docs/poc/`。

## 4. 不做（首版）与原因

GMFSS / IFRNet / AnimeSR / TSPAN / GIMM：PyTorch 专属实现、ONNX 导出链路复杂或收益不明显。
用户自定义 `.pth` 导入：需要解任意网络结构，违背“首版可控”。

## 5. 已验证模型（来源与哈希）

| 模型 | 来源 | ONNX 文件 / sha256 | 实测 |
|---|---|---|---|
| Real-ESRGAN x4plus | GitHub xinntao/Real-ESRGAN release v0.1.0 `RealESRGAN_x4plus.pth`（sha256 `4fa0d389…d682f1`） | `esrgan_x4plus_fp16.onnx`，36,348,202 字节，sha256 `5decaf09b7cafb838e5398e4ffb40bada49a16b496b454b590ecc8f00483e2dc` | 512 tile 378.3ms（2.66 tiles/s）；PyTorch 对照 PSNR 120dB |
| Real-ESRGAN x4plus-anime | GitHub xinntao/Real-ESRGAN release v0.2.2.4 `RealESRGAN_x4plus_anime_6B.pth`（sha256 `f872d837…5e99da`） | `esrgan_x4plus_anime_fp16.onnx`，9,717,174 字节，sha256 `5ad58be2e16797db32a287e427d5b3910d66853c020c214d4df048a984dc46f1` | 512 tile 119.6ms；DML vs PyTorch 92.39dB（fp32）/ PSNR 57.5dB（fp16 vs fp32） |
| OpenProteus 2×（openproteus-2x） | GitHub `Sirosky/Upscale-Hub` release OpenProteus `2x_OpenProteus_Compact_i2_70K.pth`（sha256 `a9435662…08708`；发布页未声明许可，发布前复核） | `openproteus2x_fp16.onnx`，1,216,295 字节，sha256 `5d333fe1b55dc902e47a673e582f6457c64b7d7588e1e768b1caf6319a9a9017` | 512 tile 14.9ms（67 tiles/s）；vs PyTorch PSNR 63.22dB |
| AnimeJaNai V3 Sharp 2×（animejanai-v3-sharp-2x） | the-database/AnimeJaNai V3 Sharp，`2x_AnimeJaNai_HD_V3_Sharp1_Compact_430k.pth`（取自 styler00dollar/VSGAN-tensorrt-docker models release，sha256 `ec8c3af3…2d15a`）；CC BY-NC-SA 4.0（非商用） | `animejanai_sharp2x_fp16.onnx`，1,216,295 字节，sha256 `dd558186fbb5bebae1b22aeaf2f9e99fa7849430ed960f50a0f88ece61dd81f9` | 512 tile 14.9ms（67 tiles/s）；vs PyTorch PSNR 66.95dB |
| DRUNet（drunet） | HF `deepinv/drunet` `drunet_color.pth`（sha256 `479abe3c…ec4b4`），上游 cszn/DPIR；MIT / BSD-3-Clause | `drunet_fp32.onnx`，130,586,034 字节，sha256 `f90e1a4c7e76256044f11c4c3ede987629aa7141ba3ea1d2aaa78746fd78d138` | 512 tile 43.3ms（23.1 tiles/s）；vs PyTorch PSNR 95.95dB；1× 输出；spandrel 默认噪声水平 15/255 |
| SPAN 4×（span-4x-nomos8k） | HF `Phips/4xNomosUni_span_multijpg`（CC BY 4.0，Philip Hofmann） | `span4x_fp16.onnx`，871,503 字节，sha256 `95c3fe5dd8a31d7583720db7ddc76806c7e9fa6530716cb51ddc93c60e74942d` | 512 tile 23.6ms（43.9 tiles/s）；vs PyTorch PSNR 59.84dB |
| DeH264（deh264） | HF `Phips/1xDeH264_realplksr`（CC BY 4.0，Philip Hofmann） | `deh264_fp16.onnx`，15,092,090 字节，sha256 `3704a9f2fbd4ecaa2bc043069a0190f02b47921f3a273df111c2e38e9759caf8` | 512 tile 155ms；vs PyTorch PSNR 54.24dB；1× 输出 |
| RIFE 4.22-lite | `Bash2X/RIFE-Models` `RIFE_v4.22.lite.zip`（MIT；4 个 IFBlock，scales 8/4/2/1）；**发布前同理复核来源** | `rife/rife422lite.onnx`，19,569,200 字节，sha256 `1571debb82224be2be1c2b5c0024940dd3235e37572a07befc303765804ae1db` | 1280×768 26.8ms/帧（4.26 为 29.0ms）；vs PyTorch PSNR 101.37dB；fp16 导出不可用，保持 fp32 |
| RIFE 4.26 | HF `lopi999/rife_v4.26`（`IFNet_HDv3.py` + `flownet.pkl`，pkl sha256 `45c7f741…6f53f`）；**发布前换官方 `hzwer/Practical-RIFE` 来源** | `rife/rife426.onnx`，22,786,858 字节，sha256 `577beda35445a576307747adad0a8965d28ac6bd6f56b8202ee3f5124eb31088` | 1280×768 29.0ms/帧；vs PyTorch PSNR 100.28dB；要求 H/W 为 64 倍数 |

> 两条经验：ESRGAN 先转 fp16 再上 DirectML（速度 +58%）；RIFE 动态 warp 需要 `scripts/poc/rife_warp.py` 重写（原版 `warplayer` 会把尺寸固化），管线对边缘复制 pad 后裁回。
> 导入命令：`dxvideo-cli models import <模型id> <onnx文件>`（校验 sha256 后原子落盘）。

## 6. 待办（P2 界面成型后、P4 打包前）

- [x] 模型补齐第一批（3 个）：`span-4x-nomos8k`、`deh264`、`rife-4.22-lite` —— 已导出 ONNX、数值对照、回填 catalog
- [x] 模型补齐第二批（3 个）：`openproteus-2x`、`animejanai-v3-sharp-2x`、`drunet` —— 已导出 ONNX、数值对照、回填 catalog；9/9 全部就绪，e2e 逐个跑通
- [ ] 发布前复核许可：`animejanai-v3-sharp-2x` 为 CC BY-NC-SA 4.0（非商用、署名、同许可）；`openproteus-2x` 作者发布页未声明许可，需确认或替换后再公开分发
- [ ] 为已验证模型准备公开下载地址（`download_url`），让 `models fetch` 与界面引导下载可用
- [ ] 发布前逐项复核 license 字段；无法确认许可的模型不随发行版下载

## 7. 许可复查与替换建议（2026-12-29，待用户确认，**尚未执行**）

用户要求内置模型“完全开源、不需要再跟作者逐一复核”。以下为当前 9 个模型的许可复查结论与建议替换清单；本版 v0.3 仍使用现有 9 个模型（仅补 `orig_name` 显示原模型名），待确认后再换。

### 7.1 现状

| 模型 | 许可 | 能否直接再分发（含商用） | 说明 |
|---|---|---|---|
| `realesrgan-x4plus`、`esrgan-x4plus-anime` | BSD-3-Clause | 可以 | 权重随官方 xinntao/Real-ESRGAN 仓库发布，保留版权声明即可；**不需要**“发布前复核” |
| `span-4x-nomos8k`、`deh264` | CC BY 4.0 | 可以（只需署名） | Phips 发布页明确标注 |
| `drunet` | MIT（DPIR）/ BSD-3（deepinv） | 可以 | 作者 cszn / deepinv 明确 |
| `rife-4.26`、`rife-4.22-lite` | MIT（Practical-RIFE 仓库原文：模型下载链接与项目同为 MIT） | 可以 | 建议改从官方 `hzwer/Practical-RIFE` 重新下载权重并核对 sha256，去掉第三方镜像来源 |
| `openproteus-2x` | 作者发布页未声明 | **不确定** | 无法确认即不应随公开发行版分发 |
| `animejanai-v3-sharp-2x` | CC BY-NC-SA 4.0 | **不可商用** | 非商业条款，自用可以，公开分发/商用不行 |

### 7.2 建议替换（替换后全部可商用、无需联系作者）

| 替换对象 | 推荐模型 | 许可 | 备注 |
|---|---|---|---|
| `openproteus-2x`（实拍高画质 2×） | `2x-NomosUni_span_multijpg`（Phips，SPAN 2×，2023-12） | CC BY 4.0 | 同为 Phips 的 CC BY 4.0 系列，可直接替换角色；需导出 ONNX fp16、哈希与实测 |
| `animejanai-v3-sharp-2x`（动漫锐利 2×） | `2x-ModernSpanimationV1`（TNTwise，SPAN 2×，2024-04，面向现代动漫视频） | MIT | 动漫 2×、MIT 可商用；需导出 ONNX fp16、哈希与实测 |
| `rife-4.26`、`rife-4.22-lite` 来源 | 官方 `hzwer/Practical-RIFE` 发布的权重 | MIT | 仅更换下载来源并核对 sha256，模型行为不变 |

替换后许可构成：BSD-3 ×2、CC BY 4.0 ×3、MIT ×4 —— 全部允许再分发与商用（CC BY 4.0 在 NOTICE 中署名即可），不再需要逐一联系作者确认。

### 7.3 其他候选（均 CC BY 4.0，Phips）

- `2xHFA2kSPAN`、`2xHFA2kAVCOmniSR`、`2xHFA2kAVCSRFormer_light`、`2xHFA2kShallowESRGAN`：可作备选。
- **不可用（非商用 NC）**：`2x-AnimeUp`、`2x-AniScale`、`Ani4K v2`、`2x-AnimeSharpV4`。

### 7.4 确认后要做的事

1. 下载/导出新权重为 ONNX（fp16 优先），数值对照并记录 sha256 到本文件第 5 节与 `NOTICE`。
2. 更新 `models/catalog.json`（id、file、sha256、license、source、orig_name），同步 `NOTICE` 与 `README`/`packaging/README.txt` 的模型列表。
3. 更新 e2e 的模型 id / 输出尺寸断言与预设推荐规则，重跑工作区测试、e2e（开发布局 + 绿色版）、重打绿色版。
4. 若用户不想换：保留现状，但公开分发前需就 `openproteus-2x` 联系作者确认许可、并将 `animejanai-v3-sharp-2x` 限定为自用（勿公开分发）。
