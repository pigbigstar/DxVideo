# 10VE · 视频增强器

一个为 Windows 11 打造的、极简的本地视频超分 / 补帧工具。
拖入视频 → 选一张卡片 → 点开始。没有术语，没有 Python，没有 pip。

- **项目代号**：10VE（正式产品名待定）
- **当前阶段**：立项完成，准备 P0 可行性门禁
- **运行环境**：Windows 11 x64，NVIDIA RTX 3080（10GB），DirectML 推理
- **状态**：早期开发中，不可用

## 文档

| 文档 | 内容 |
|---|---|
| [docs/PRD.md](docs/PRD.md) | 产品需求：给谁用、解决什么、不做什么 |
| [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) | 技术架构与数据流 |
| [docs/DESIGN.md](docs/DESIGN.md) | 设计系统与交互规范 |
| [docs/MODELS.md](docs/MODELS.md) | 首版 9 个模型的选型与状态 |
| [docs/ROADMAP.md](docs/ROADMAP.md) | 阶段、门禁与验收标准 |
| [docs/DEV.md](docs/DEV.md) | 开发流程与约定 |
| [docs/adr/](docs/adr/) | 架构决策记录 |
| [CHANGELOG.md](CHANGELOG.md) | 变更记录 |

## 来源声明

本项目在交互形态上参考了 [TNTwise/REAL-Video-Enhancer](https://github.com/TNTwise/REAL-Video-Enhancer)（AGPL-3.0），
但代码为独立实现，不包含上游源码。模型权重版权归各自作者所有，详见 [docs/MODELS.md](docs/MODELS.md)。
