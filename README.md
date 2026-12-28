# 10VE · 视频高清放大 / 补帧

一个为 Windows 11 打造的、极简的本地视频超分 / 补帧工具。
把视频拖进来 → 选「高清放大 / 补帧 / 一起做」→ 点开始。没有术语，没有 Python，没有 pip。
**推理和视频编码默认都走显卡，导出固定为 MP4，所有处理都在本机完成、不上传。**

![已载入页](docs/images/app-loaded.png)

## 现在能做什么（v0.2.0 桌面版）

- **三种处理方式**：高清放大（×4 或 ×2）、补帧（帧率翻倍）、一起做；界面同屏可选放大模型、补帧方案和预设（内置 3 个 + 自己存）。
- **默认用显卡**：推理走 DirectML（不需要装 CUDA / cuDNN）；视频编码自动探测 NVIDIA NVENC → Intel QSV → AMD AMF，都不支持才回退 CPU（x264）。实际用的编码器在“更多设置 → 硬件加速”里看得到。
- **导出固定 MP4**：H.264 + yuv420p + faststart；音频尽量原样保留（不兼容的编码转 AAC 192k）；输出名自动加 `_clear` / `_smooth` / `_enhanced`，不覆盖原片。
- **处理过程看得见**：进度、剩余时间、当前进度对应的画面预览；可暂停 / 继续 / 取消（取消会清理半成品）。
- **完成后**：原片 / 处理后对比滑块（拖中间的分隔柄或方向键）、“打开所在文件夹”、“再做一次”、“换个方案”，以及带缩略图的“最近处理”。
- **更多设置**：输出质量（标准 / 高 / 极高）、处理速度（自动 / 更快 / 更好）、保存位置、浅色 / 深色外观、模型文件夹、复制脱敏诊断信息。
- **命令行版 `10ve-cli`**：`probe / run / presets / models / doctor`，适合批处理；`--encoder auto|nvenc|qsv|amf|x264`。

| 处理中 | 完成对比 | 更多设置 |
|---|---|---|
| ![处理中](docs/images/app-processing.png) | ![完成](docs/images/app-done.png) | ![设置](docs/images/app-settings.png) |

## 直接使用（绿色版）

1. 准备 FFmpeg：把 `ffmpeg.exe` 和 `ffprobe.exe` 放到 `C:\Program Files\FFmpeg\`（或解压目录里，或加入 PATH）。应用会自己找。
2. 解压 `10VE-0.2.0-win-x64.zip`，双击 `10VE.exe`。
3. 把视频拖进窗口开始用。详细说明见包内 `README.txt`。

> 绿色版由 `bash scripts/package.sh` 生成：`dist/10VE-<版本>-win-x64/` 与同名 zip（约 226MB，内含 9 个已校验模型、ONNX Runtime + DirectML、WebView2 引导库、worker 与 CLI）。
> 没有做安装包（MSI/NSIS）：本机没有 MSVC 工具链，且首版只面向自用。

## 快速开始（开发）

需要：Rust（GNU 工具链，见 `rust-toolchain.toml` 与 `docs/DEV.md`）、ffmpeg/ffprobe、ONNX Runtime DirectML 运行库、模型权重（约 70MB，不进 git）。

```bash
bash scripts/build.sh            # 产物：target/release/10ve-cli.exe 与 10ve-worker.exe
bash scripts/test.sh             # 工作区单测（60 项）
bash scripts/build-desktop.sh    # 桌面应用：apps/desktop/target/release/tenve-desktop.exe
bash scripts/run-desktop.sh      # 开发方式启动（自动指向仓库内模型/运行库）
node apps/desktop/tests/e2e.mjs  # 真实桌面端到端自测（43 项断言，约 2 分钟；含 9 个模型逐个跑通与“一起做”）
bash scripts/package.sh          # 绿色版 zip（需先 build-desktop）
```

模型：`models/catalog.json` 共 9 个，**全部已验证**：实拍 4× `realesrgan-x4plus`、动漫 4× `esrgan-x4plus-anime`、实拍高画质 2× `openproteus-2x`、实拍快速 4× `span-4x-nomos8k`、动漫锐利 2× `animejanai-v3-sharp-2x`、去压缩块 1× `deh264`、通用降噪 1× `drunet`、质量优先补帧 `rife-4.26`、速度优先补帧 `rife-4.22-lite`。用 `10ve-cli models list` 查看；`models import <id> <onnx>` 导入并校验 sha256。

## 文档

| 文档 | 内容 |
|---|---|
| [docs/PRD.md](docs/PRD.md) | 产品需求：给谁用、解决什么、不做什么 |
| [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) | 技术架构与数据流 |
| [docs/DESIGN.md](docs/DESIGN.md) | 设计系统与交互规范 |
| [docs/MODELS.md](docs/MODELS.md) | 首版 9 个模型的选型与状态 |
| [docs/ROADMAP.md](docs/ROADMAP.md) | 阶段、门禁与验收标准 |
| [docs/DEV.md](docs/DEV.md) | 开发流程、环境、命令速查、桌面应用调试 |
| [docs/p1/P1-report.md](docs/p1/P1-report.md) | P1 验收报告（核心链路实测数据） |
| [docs/p2/P2-report.md](docs/p2/P2-report.md) | P2/P3 验收报告（桌面应用、硬件编码、绿色版） |
| [docs/poc/P0-report.md](docs/poc/P0-report.md) | P0 可行性门禁报告 |
| [docs/adr/](docs/adr/) | 架构决策记录 |
| [CHANGELOG.md](CHANGELOG.md) | 变更记录 |

## 许可证与来源

- 本项目代码：MIT（见 [LICENSE](LICENSE)）。
- 本项目为独立实现（洁净室）：不包含 [TNTwise/REAL-Video-Enhancer](https://github.com/TNTwise/REAL-Video-Enhancer)（AGPL-3.0）的任何源码，仅在产品形态上参考并致谢。
- 模型权重版权归各自作者所有（Real-ESRGAN：BSD-3-Clause；RIFE：MIT），第三方组件与模型许可见 [NOTICE](NOTICE)。
- FFmpeg 不随包分发，由用户自行安装。
