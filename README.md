# 10VE · 视频增强器

一个为 Windows 11 打造的、极简的本地视频超分 / 补帧工具。
拖入视频 → 选一张卡片 → 点开始。没有术语，没有 Python，没有 pip。

- **项目代号**：10VE（正式产品名待定）
- **当前阶段**：P1 核心链路已通过（`v0.1.0-p1`）；正在做 **P2 界面**
- **运行环境**：Windows 11 x64，NVIDIA RTX 3080（10GB），DirectML 推理（零 NVIDIA 库下载）
- **状态**：核心引擎与命令行可用；图形界面尚未完成，早期开发中

## 现在能做什么

- 完整处理视频：超分（×4）、补帧（2×）、两者组合；音频直通（不兼容编码自动转 AAC）；输出 MP4（H.264）。
- 三张卡片即三个内置预设：更清楚 / 更流畅 / 两个都要；不选时按规则自动推荐。
- 推理在独立 worker 进程：崩溃自动重启并重试当前帧；取消会清理半成品。
- 实测（3 秒 720p30 测试片，两个都要）：90 帧 → 180 帧 5120×2880@60fps，2 分 39 秒。详见 [docs/p1/P1-report.md](docs/p1/P1-report.md)。

## 快速开始（开发）

需要本机具备：Rust（GNU 工具链，见 `rust-toolchain.toml` + `docs/DEV.md`）、ffmpeg/ffprobe、ONNX Runtime DirectML 运行库、模型权重（约 70MB，不进 git）。

```bash
bash scripts/build.sh          # 产物：target/release/10ve-cli.exe 与 10ve-worker.exe
bash scripts/test.sh           # 工作区单测

C=docs/poc/cache; B=target/release/10ve-cli.exe
$B doctor --runtime "$C/ort-runtime/onnxruntime.dll" --models-dir "$C"
$B run "$C/sample_720p30.mp4" --out "$C/out.mp4" \
   --models-dir "$C" --runtime "$C/ort-runtime/onnxruntime.dll"
```

模型：`models/catalog.json` 共 9 个，已验证 3 个（实拍 x4plus、动漫 x4plus-anime、补帧 RIFE 4.26），其余 6 个待导出。用 `10ve-cli models list` 查看；`models import <id> <onnx>` 导入并校验 sha256。

## 文档

| 文档 | 内容 |
|---|---|
| [docs/PRD.md](docs/PRD.md) | 产品需求：给谁用、解决什么、不做什么 |
| [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) | 技术架构与数据流 |
| [docs/DESIGN.md](docs/DESIGN.md) | 设计系统与交互规范 |
| [docs/MODELS.md](docs/MODELS.md) | 首版 9 个模型的选型与状态 |
| [docs/ROADMAP.md](docs/ROADMAP.md) | 阶段、门禁与验收标准 |
| [docs/DEV.md](docs/DEV.md) | 开发流程、环境与命令速查 |
| [docs/p1/P1-report.md](docs/p1/P1-report.md) | P1 验收报告（实测数据与复现命令） |
| [docs/poc/P0-report.md](docs/poc/P0-report.md) | P0 可行性门禁报告 |
| [docs/adr/](docs/adr/) | 架构决策记录 |
| [CHANGELOG.md](CHANGELOG.md) | 变更记录 |

## 来源声明

本项目在交互形态上参考了 [TNTwise/REAL-Video-Enhancer](https://github.com/TNTwise/REAL-Video-Enhancer)（AGPL-3.0），
但代码为独立实现，不包含上游源码。模型权重版权归各自作者所有，详见 [docs/MODELS.md](docs/MODELS.md)。
