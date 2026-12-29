# DxVideo · 视频高清放大 / 补帧

一个为 Windows 11 打造的、极简的本地视频超分 / 补帧工具。
把视频拖进来 → 拖时间轴选一帧，用滑块对比原片与高清化后的效果 → 满意了处理整段 → 结果仍是可播放、可逐帧的滑块对比。
没有术语，没有 Python，没有 pip，**连 FFmpeg 都不用装**。
**推理和视频编码默认都走显卡，导出固定为 MP4，所有处理都在本机完成、不上传。**

![一页工作台：选帧单帧对比](docs/images/app-workspace.png)

## 下载

- **绿色版（免安装，解压即用）**：[Releases 下载 `DxVideo-0.8.3-win-x64.zip`](https://github.com/pigbigstar/DxVideo/releases/latest)（47.7MB，内置 5 个模型与精简 FFmpeg）
- **系统要求**：Windows 10 1903+ / Windows 11（64 位）；需要 WebView2 运行时（Windows 11 已内置）；建议使用独立显卡或较新的核显——超分/补帧推理走 DirectML，视频编码自动选 NVENC / QSV / AMF，都不支持时回退 CPU（较慢，仍可用）。
- **问题反馈**：[GitHub Issues](https://github.com/pigbigstar/DxVideo/issues)（请附上「更多设置 → 关于 → 复制诊断信息」的内容，已自动脱敏）。
- 许可证与模型许可见[许可证与来源](#许可证与来源)；模型均为可免费再分发权重（AnimeJaNai V3 为 CC BY-NC-SA 4.0，**仅限非商业使用**）。

## 现在能做什么（v0.8.3 桌面版）

- **更直接的方案栏（v0.8.3）**：去掉处理方式三张卡片、全部「自动」选项和预设。右侧只剩三项显式选择：放大模型（不放大 + 4 个模型）、输出倍率（默认模型直出，超 4096 自动降档并置灰超限项）、补帧（不补帧 + RIFE 4.26）。选了模型就是放大，不补帧就是不补帧，两个都选「无」时禁用开始。打开视频会按分辨率 / 帧率预选具体模型并标注（不再显示“自动”）。模型下拉文案精简、不再出现“非商用”；模型许可说明统一放在「更多设置 → 关于」。
- **更简洁的设置（v0.8.2）**：去掉容易误解或普通用户用不到的「输出质量 / 处理速度 / 模型文件夹」——桌面端导出固定用高画质（CRF 18）与自动编码档，需要细调可用命令行 `--crf` / `--encoder-preset`；「最近处理」可一键清空（只清记录，不删已生成的视频）；更多设置底部新增「关于」（版本 / 作者 / GitHub）与诊断信息。
- **更小、更快（v0.8.1）**：绿色版 zip 从 95.9MB 降到 **47.7MB（-50%）**：模型 5 个合计 31MB（原 57MB，权重 fp16 存储 + 量化/转置融合进模型尾部直接输出 8 位）、DirectML.dll 改用系统自带、内置 FFmpeg 精简到 22.5MB（原 56MB）。处理端解码 / 推理 / 编码三段并行、4× 模型带 2× 直出变体、worker 退出不再等 3.5 秒；实测（RTX 3080，720p30 60 帧 `clip720.mp4`，对比 v0.7.0）：动漫 4×→2× 从 19.7s 降到 **8.5s（约 2.3 倍）**，20 秒长片（600 帧）约 **7.4 帧/秒**（v0.7 约 3 帧/秒），补帧 60→120 帧从 4.7s 降到 **2.9s**，实拍 2× 9.6s。模型、画质与功能与 v0.7 一致。
- **一页工作台**：除“更多设置”外全部在同一页——顶部文件条，左侧舞台 + 时间轴，右侧方案栏（放大模型 / 输出倍率 / 补帧 / 输出摘要 / 开始处理整段）。处理中也留在同一页（进度、剩余时间、画面预览、暂停/取消），完成后再切换到整段结果对比。
- **拖时间轴选帧，单帧滑块对比**：时间轴按帧步进（`‹ ›` 逐帧可点），拖动时先低清速览，松手即用当前方案处理这一帧并与原片滑块对比（默认 50%，指针拖动或 ←/→ 微调）；换放大模型、输出倍率或补帧会**自动重算当前帧**。
- **原片就是原片**：单帧原片与处理后都是**无损 PNG、原始分辨率**的本地文件（不再走 960 宽 JPEG 预览），去掉了旧版对比层上的模糊/降饱和滤镜；舞台按视频真实画幅显示（4:3 / 16:9 / 竖屏都不裁切）。
- **放大预览（看清细节）**：单帧舞台支持**滚轮缩放（1×–8×，以光标为锚）+ 拖动平移**，`适应 | 1:1 | − | +` 工具条、双击在「适应 ↔ 1:1」切换、键盘 `+` / `-` / `0`；**放大镜**（跟随光标的浮窗，左原片 / 右处理后同一局部，滚轮切 2×/3×/4×）；**大图模式**（隐藏右侧方案栏，铺满窗口，Esc 退出）。放大后分界线仍按屏幕比例切分、两侧对齐同一视野。
- **三项显式选择**：放大模型（不放大 / 实拍 · 快速 2×（NomosUni）/ 实拍 · 精修 4×（较慢，RealPLKSR）/ 动漫 / 3D · 4×（Real-ESRGAN）/ 动漫 · 锐利 2×（AnimeJaNai V3））、输出倍率、补帧（不补帧 / 流畅补帧（RIFE 4.26））。选了模型就是放大、补帧选了 RIFE 就是补帧，两者一起选即原来的一起做；不放大时单帧区只显示原片并附一句说明。没有「自动」和预设，打开视频时会直接预选好具体模型，可随时改选。
- **输出倍率与 4× 超采样**：用放大模型时可选输出倍率（2× 模型：2× 直出 / 1×；4× 模型：4× 直出 / 2× / 1×），默认模型直出。直出会超过显卡 H.264 编码上限 4096 时，自动退到不超限的最高倍率（例如 720p + 4× 默认 2× 超采样，输出 2560×1440，画面比原生 2× 更干净），超限选项在下拉里置灰并标注。1× 表示先超分修复再缩回原分辨率。单帧对比同样遵守超采样并标注 `4× 超采样到 2×`；视频本身超限时会在开始前拦住。
- **整段视频对比**：结果视图仍是原片与结果两个视频同步播放，时间轴可拖到任意位置、可上一帧 / 下一帧（按输出帧率）、可播放 / 暂停（空格键也行），可拖动分界线左右对比；视频无法在界面解码时自动回退为逐帧无损抽图。「返回预览」回到同一页的帧视图，可继续换方案。
- **最近处理**：空状态列出最近记录，点任意一条直接打开原片与结果的整段对比，并能返回预览；右上角「清空」（二次确认）只清记录、不删已生成的视频，输出文件已不存在的记录会自动隐藏。
- **默认用显卡**：推理走 DirectML（不需要装 CUDA / cuDNN）；视频编码自动探测 NVIDIA NVENC → Intel QSV → AMD AMF，都不支持才回退 CPU（x264）。实际用的编码器在“更多设置 → 硬件加速”里看得到。
- **导出固定 MP4**：H.264 + yuv420p + faststart；音频尽量原样保留（不兼容的编码转 AAC 192k）；输出名自动加 `_clear` / `_smooth` / `_enhanced`，不覆盖原片。
- **处理过程看得见**：进度、剩余时间、当前进度对应的画面预览；可暂停 / 继续 / 取消（取消会清理半成品）。
- **更多设置**：保存位置、浅色 / 深色外观、硬件加速（显示实际推理与编码器）、关于（版本 / 作者 / GitHub、代码与模型许可说明）与复制脱敏诊断信息。
- **内置精简 FFmpeg**：绿色版自带自建的精简 `ffmpeg/ffmpeg.exe`（`--enable-small -Os`，17.3MB）与极简 `ffmpeg/ffprobe.exe`（只做媒体探测，5.2MB），两个 exe 合计约 22.5MB（原完整版 322MB），解压即用；保留全部解码器与常见容器、AV1 软解（libaom）、libx264 与 NVENC/QSV/AMF 硬编、AAC/PNG/MJPEG。自定义安装的 FFmpeg 仍可通过环境变量 / 设置覆盖。
- **旧版数据自动迁移**：首次启动会把旧 `%LOCALAPPDATA%\10VE` 里的设置、预设、最近处理复制到 `%LOCALAPPDATA%\DxVideo`（不覆盖已有文件，旧目录保留）。
- **命令行版 `dxvideo-cli`**：`probe / run / presets / models / doctor`，适合批处理；`--encoder auto|nvenc|qsv|amf|x264`。

> 升级说明（v0.5 → v0.6）：单帧舞台加了放大预览（滚轮缩放 / 平移、放大镜、大图模式）；内置 FFmpeg 换成自建精简版，绿色版 zip 从 187MB 降到约 85MB —— 解码、探测、编码能力与原来一致（AV1 由 libaom 软解）。

| 选帧对比（补帧只显示原片） | 处理中（同一页） | 整段结果对比 |
|---|---|---|
| ![选帧对比](docs/images/app-frame-smooth.png) | ![处理中](docs/images/app-processing.png) | ![结果对比](docs/images/app-result.png) |

| 720p + 4×：单帧超采样到 2× | 4:3 画幅不裁切 | 更多设置 |
|---|---|---|
| ![超采样单帧](docs/images/app-supersample.png) | ![4:3 画幅](docs/images/app-aspect43.png) | ![设置](docs/images/app-settings.png) |

| 缩放 + 放大镜（左原片 / 右处理后） | 大图模式（隐藏方案栏） |
|---|---|
| ![放大镜](docs/images/app-zoom-loupe.png) | ![大图模式](docs/images/app-bigview.png) |

| 高清放大结果 320×180 | 空状态与最近处理 |
|---|---|
| ![放大结果](docs/images/app-result-clarity.png) | ![最近处理](docs/images/app-recent.png) |

| 720p + 4× 超采样：整段结果 2560×1440 | 一起做（4× 放大 + 补帧）结果 640×360 |
|---|---|
| ![超采样整段结果](docs/images/app-supersample-result.png) | ![一起做结果](docs/images/app-result-both.png) |

> 截图来自 e2e 自测使用的小尺寸测试片（`tiny.mp4` 等彩条测试图案），不是实际影片画面；用于展示界面与流程。

## 直接使用（绿色版）

1. 从 [Releases](https://github.com/pigbigstar/DxVideo/releases/latest) 下载 `DxVideo-0.8.3-win-x64.zip`，解压后双击 `DxVideo.exe`。FFmpeg 已内置在 `ffmpeg/` 里，不需要再装（DirectML 用 Windows 10 1903+ 系统自带的，需要系统有 WebView2 运行时）。
2. 把视频拖进窗口（或点“点击选择”，或把视频拖到 `DxVideo.exe` 图标上）。
3. 拖时间轴选一帧看原片/处理后对比；看不清细节时滚轮缩放、拖动平移，或打开「放大镜」「大图」；右侧换放大模型、输出倍率或补帧会自动重算这一帧（放大模型选「不放大」即只补帧，两个都不选会禁用开始）。
4. 满意后点「开始处理整段」；处理后同一页切换到整段对比：拖分界线、拖时间轴、`‹ ›` 逐帧、空格播放/暂停。

> 绿色版由 `bash scripts/package.sh` 生成：`dist/DxVideo-<版本>-win-x64/` 与同名 zip（内含 5 个已校验模型及 animevideov3 的 2× 变体、ONNX Runtime（DirectML 用系统自带）、内置精简 FFmpeg、WebView2 引导库、worker 与 CLI）；v0.8.3 的 zip 为 47.7MB（目录 78MB）。
> 暂未提供安装包（MSI/NSIS），目前只发布绿色版 zip（解压即用、不写注册表）。

## 快速开始（开发）

需要：Rust（GNU 工具链，见 `rust-toolchain.toml` 与 `docs/DEV.md`）、ffmpeg/ffprobe（可用 `docs/poc/cache/ffmpeg/bin/` 里的完整缓存）、ONNX Runtime DirectML 运行库、模型权重（约 31MB，不进 git）。打包用的精简 FFmpeg 由 `bash scripts/build-ffmpeg.sh` 自建到 `vendor/ffmpeg/bin/`（gitignored，需要 w64devkit、curl、unzip、git、perl）。

```bash
bash scripts/build.sh            # 产物：target/release/dxvideo-cli.exe 与 dxvideo-worker.exe
bash scripts/test.sh             # 工作区单测
bash scripts/build-desktop.sh    # 桌面应用：apps/desktop/target/release/DxVideo.exe
bash scripts/run-desktop.sh      # 开发方式启动（自动指向仓库内模型/运行库）
bash scripts/build-ffmpeg.sh     # 自建精简 FFmpeg（--enable-small）与极简 ffprobe → vendor/ffmpeg/bin（打包用）
python scripts/test-ffmpeg-min.py # 精简 FFmpeg 格式回归（123 项）
node apps/desktop/tests/e2e.mjs  # 真实桌面端到端自测（约 2 分钟；155 项断言：一页工作台、选帧对比、放大预览、4 个放大模型逐帧跑通、整段补帧/放大/一起做、720p 超采样与 4× 降档、4:3 画幅、设置面板/关于许可与最近处理清空）
bash scripts/package.sh          # 绿色版 zip（需先 build-desktop；默认内置 vendor/ffmpeg/bin 精简 FFmpeg）
```

模型：`models/catalog.json` 共 5 个，全部已验证、可免费再分发：实拍快速 2× `nomosuni-2x`（CC BY 4.0）、实拍精修 4× `realplksr-webphoto-4x`（CC BY 4.0）、动漫与 3D 4× `animevideov3-4x`（BSD-3；带 2× 输出变体）、动漫锐利 2× `animejanai-v3-sharp-2x`（CC BY-NC-SA 4.0，**非商用**）、流畅补帧 `rife-4.26`（MIT，官方源）。v0.8 起模型文件均为「权重 fp16 存储 + fp32 计算 + 尾部 uint8 输出」格式（合计约 31MB）。用 `dxvideo-cli models list` 查看；`models import <id> <onnx>` 导入并校验 sha256。选型、实测与许可记录见 `docs/MODELS.md`。

## 文档

| 文档 | 内容 |
|---|---|
| [docs/PRD.md](docs/PRD.md) | 产品需求：给谁用、解决什么、不做什么 |
| [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) | 技术架构与数据流 |
| [docs/DESIGN.md](docs/DESIGN.md) | 设计系统与交互规范 |
| [docs/MODELS.md](docs/MODELS.md) | 5 个模型的选型、实测数据与许可 |
| [docs/ROADMAP.md](docs/ROADMAP.md) | 阶段、门禁与验收标准 |
| [docs/DEV.md](docs/DEV.md) | 开发流程、环境、命令速查、桌面应用调试 |
| [docs/p1/P1-report.md](docs/p1/P1-report.md) | P1 验收报告（核心链路实测数据） |
| [docs/p2/P2-report.md](docs/p2/P2-report.md) | P2/P3/P4 验收报告（桌面应用、硬件编码、绿色版） |
| [docs/poc/P0-report.md](docs/poc/P0-report.md) | P0 可行性门禁报告 |
| [docs/adr/](docs/adr/) | 架构决策记录 |
| [CHANGELOG.md](CHANGELOG.md) | 变更记录 |

## 作者与项目地址

- 作者：Pigbigstar（[@pigbigstar](https://github.com/pigbigstar)）
- GitHub：[github.com/pigbigstar/DxVideo](https://github.com/pigbigstar/DxVideo)
- 问题反馈：[Issues](https://github.com/pigbigstar/DxVideo/issues)（请附上「更多设置 → 关于 → 复制诊断信息」的内容）

## 许可证与来源

- 本项目代码：MIT（见 [LICENSE](LICENSE)）。
- 本项目为独立实现（洁净室）：不包含 [TNTwise/REAL-Video-Enhancer](https://github.com/TNTwise/REAL-Video-Enhancer)（AGPL-3.0）的任何源码，仅在产品形态上参考并致谢。
- 绿色版内置 FFmpeg（自建精简版 FFmpeg 8.1，GPLv3，构建脚本 `scripts/build-ffmpeg.sh`，独立可执行文件，由主程序以命令行方式调用；许可证在 `ffmpeg/COPYING.GPLv3.txt`，来源见 [NOTICE](NOTICE) 与 [ffmpeg.org](https://ffmpeg.org/download.html)）。
- 模型权重版权归各自作者所有，第三方组件与模型许可见 [NOTICE](NOTICE)。
