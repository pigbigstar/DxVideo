# DxVideo · 视频高清放大 / 补帧

一个为 Windows 11 打造的、极简的本地视频超分 / 补帧工具。
把视频拖进来 → 先看 2 秒效果 → 满意了处理整段 → 完成页左右拖动、任意逐帧对比。
没有术语，没有 Python，没有 pip，**连 FFmpeg 都不用装**。
**推理和视频编码默认都走显卡，导出固定为 MP4，所有处理都在本机完成、不上传。**

![已载入页](docs/images/app-loaded.png)

## 现在能做什么（v0.4.0 桌面版）

- **三种处理方式**：高清放大（×4 或 ×2）、补帧（帧率翻倍）、一起做；界面同屏可选放大模型、补帧方案和预设（内置 3 个 + 自己存）。模型选项显示中文角色并附原模型名（如 `实拍通用 2× 放大（2x-NomosUni_span_multijpg）`）。
- **4× 超采样到 2×（先放大 4 倍再缩 2 倍）**：用 4× 模型时多一个「输出倍率」：默认自动——最长边放得下 4096 就 4× 直出，放不下（例如 720p×4 = 5120×2880 超出显卡 H.264 编码上限）就自动先 4× 放大再缩到 2× 输出 2560×1440，画面比原生 2× 更干净；也可以手动选「2× 超采样」。输出仍超限时会在开始前拦住并用中文提示。
- **先看 2 秒效果**：点「先看 2 秒效果」，用当前方案真实处理前 2 秒并直接进入对比；满意就点「满意，处理整段视频」，不满意「返回调整」。预览不会写进最近处理，也不会留下半成品。
- **完成页整段视频对比**：原片与结果两个视频同步播放，时间轴可拖到任意位置、可上一帧 / 下一帧（按输出帧率）、可播放 / 暂停（空格键也行），仍可拖动分界线左右对比；视频无法在界面解码时自动回退为逐帧抽图。
- **最近处理可点开对比**：点最近记录的任意一条，直接打开原片与结果的整段对比，并能返回。
- **默认用显卡**：推理走 DirectML（不需要装 CUDA / cuDNN）；视频编码自动探测 NVIDIA NVENC → Intel QSV → AMD AMF，都不支持才回退 CPU（x264）。实际用的编码器在“更多设置 → 硬件加速”里看得到。
- **导出固定 MP4**：H.264 + yuv420p + faststart；音频尽量原样保留（不兼容的编码转 AAC 192k）；输出名自动加 `_clear` / `_smooth` / `_enhanced`，不覆盖原片。
- **处理过程看得见**：进度、剩余时间、当前进度对应的画面预览；可暂停 / 继续 / 取消（取消会清理半成品）。
- **更多设置**：输出质量（标准 / 高 / 极高）、处理速度（自动 / 更快 / 更好）、保存位置、浅色 / 深色外观、模型文件夹、复制脱敏诊断信息。
- **内置 FFmpeg**：绿色版自带 `ffmpeg/ffmpeg.exe` 与 `ffmpeg/ffprobe.exe`，解压即用。自定义安装的 FFmpeg 仍可通过环境变量 / 设置覆盖。
- **旧版数据自动迁移**：首次启动会把旧 `%LOCALAPPDATA%\10VE` 里的设置、预设、最近处理复制到 `%LOCALAPPDATA%\DxVideo`（不覆盖已有文件，旧目录保留）。
- **命令行版 `dxvideo-cli`**：`probe / run / presets / models / doctor`，适合批处理；`--encoder auto|nvenc|qsv|amf|x264`。

| 处理中 | 完成对比 | 更多设置 |
|---|---|---|
| ![处理中](docs/images/app-processing.png) | ![完成](docs/images/app-done.png) | ![设置](docs/images/app-settings.png) |

| 先看 2 秒效果 | 最近处理点开对比 |
|---|---|
| ![预览效果](docs/images/app-preview.png) | ![最近处理对比](docs/images/app-recent-compare.png) |

| 720p + 4×：自动超采样到 2× | 超采样结果 2560×1440 |
|---|---|
| ![超采样选项](docs/images/app-supersample.png) | ![超采样完成页](docs/images/app-supersample-done.png) |

## 直接使用（绿色版）

1. 解压 `DxVideo-0.4.0-win-x64.zip`，双击 `DxVideo.exe`。FFmpeg 已内置在 `ffmpeg/` 里，不需要再装。
2. 把视频拖进窗口（或点“点击选择”，或把视频拖到 `DxVideo.exe` 图标上）。
3. 选处理方式，想先确认效果就点「先看 2 秒效果」；没问题点「开始」。

> 绿色版由 `bash scripts/package.sh` 生成：`dist/DxVideo-<版本>-win-x64/` 与同名 zip（内含 6 个已校验模型、ONNX Runtime + DirectML、内置 FFmpeg、WebView2 引导库、worker 与 CLI）。
> 没有做安装包（MSI/NSIS）：本机没有 MSVC 工具链，且只面向自用。

## 快速开始（开发）

需要：Rust（GNU 工具链，见 `rust-toolchain.toml` 与 `docs/DEV.md`）、ffmpeg/ffprobe（可用 `docs/poc/cache/ffmpeg/bin/` 里的缓存）、ONNX Runtime DirectML 运行库、模型权重（约 180MB，不进 git）。

```bash
bash scripts/build.sh            # 产物：target/release/dxvideo-cli.exe 与 dxvideo-worker.exe
bash scripts/test.sh             # 工作区单测
bash scripts/build-desktop.sh    # 桌面应用：apps/desktop/target/release/DxVideo.exe
bash scripts/run-desktop.sh      # 开发方式启动（自动指向仓库内模型/运行库）
node apps/desktop/tests/e2e.mjs  # 真实桌面端到端自测（约 1 分钟；含 5 个放大模型逐个跑通、对比播放器、2 秒预览、720p 超采样）
bash scripts/package.sh          # 绿色版 zip（需先 build-desktop）
```

模型：`models/catalog.json` 共 6 个，**全部已验证、许可均可再分发/商用**：实拍通用 2× `nomosuni-2x`（CC BY 4.0）、实拍精修 4× `span-4x-nomos8k`（CC BY 4.0）、动漫视频 2× `modernspanimation-2x`（MIT）、动漫插画 4× `esrgan-x4plus-anime`（BSD-3）、去压缩块 1× `deh264`（CC BY 4.0）、流畅补帧 `rife-4.26`（MIT，官方源）。用 `dxvideo-cli models list` 查看；`models import <id> <onnx>` 导入并校验 sha256。选型与许可记录见 `docs/MODELS.md`。

## 文档

| 文档 | 内容 |
|---|---|
| [docs/PRD.md](docs/PRD.md) | 产品需求：给谁用、解决什么、不做什么 |
| [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) | 技术架构与数据流 |
| [docs/DESIGN.md](docs/DESIGN.md) | 设计系统与交互规范 |
| [docs/MODELS.md](docs/MODELS.md) | 6 个模型的选型、许可与实测数据 |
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
- 绿色版内置 FFmpeg（BtbN FFmpeg-Builds 的 GPLv3 构建，独立可执行文件，由主程序以命令行方式调用；对应许可证在 `ffmpeg/COPYING.GPLv3.txt`，源码见 [BtbN/FFmpeg-Builds](https://github.com/BtbN/FFmpeg-Builds) 与 [ffmpeg.org](https://ffmpeg.org/download.html)）。
- 模型权重版权归各自作者所有，第三方组件与模型许可见 [NOTICE](NOTICE)。
