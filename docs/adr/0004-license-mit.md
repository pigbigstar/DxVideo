# ADR-0004 · 许可证选择：MIT

- 日期：2026-12-29
- 状态：已接受（承接 ADR-0002 的待定项；用户已授权项目总负责人独立决定）
- 决策人：项目总负责人

## 背景

ADR-0002 确定本项目为洁净室实现，代码许可不受 AGPL 约束，最终选择留待发布前确认。现在进入打包与开源发布阶段（P4/P5），需要落地 LICENSE 与 NOTICE。

## 决策

1. 项目代码采用 **MIT License**（见根目录 `LICENSE`）：最短、最宽松，方便他人复用与二次分发，也与我们“不复制上游代码”的洁净室立场一致。
2. 模型权重与第三方组件按各自许可在 `NOTICE` 中单独声明：
   - Real-ESRGAN 权重：BSD-3-Clause（保留版权与许可声明即可再分发）；
   - RIFE 权重：MIT（Practical-RIFE 原项目许可）；
   - ONNX Runtime / DirectML / WebView2Loader：Microsoft 许可（MIT / WebView2 SDK 可再分发条款）；
   - FFmpeg：不随包分发，由用户自行安装（避开 LGPL/GPL 构建差异）。
3. RIFE 4.26 的 ONNX 目前由 HuggingFace 镜像权重导出；正式对外发布前若版权存疑，替换为官方 `hzwer/Practical-RIFE` 权重重新导出（列为发布前检查项）。
4. 若项目所有者日后要求改为 AGPL-3.0，仅需替换 `LICENSE` 文件并更新 NOTICE，不影响本 ADR 的洁净室约定与历史提交。

## 后果

- 正面：发布简单；GitHub 上直接可用；对使用者无附加义务。
- 负面：无法阻止他人闭源使用本项目代码；模型许可仍需逐项维护。
