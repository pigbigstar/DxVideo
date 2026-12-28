# ADR-0001 · 技术栈：Rust + Tauri 2 + ONNX Runtime (DirectML)

- 日期：2026-12-29
- 状态：已接受
- 决策人：项目总负责人（经用户确认约束条件）

## 背景

上游 REAL Video Enhancer 是 PySide6 + 便携 Python 后端，用户痛点是：启动下载大量 Python 碎文件、UI 丑、无中文。
用户希望 Rust 重写、极简、苹果风格、7 岁可用；并明确：Win11、首版只面向本机 RTX 3080、不下载 NVIDIA 库。

## 决策

1. 全栈 Rust：核心与管线 Rust 实现；界面用 **Tauri 2**（系统 WebView2）而不是纯 Rust GUI 框架，原因是“苹果级精致”在 Web 技术栈下成本最低、生态最全。
2. 推理不重写网络，用 **ONNX Runtime**（Rust `ort` crate），EP 固定 **DirectML**（Windows 自带，不需要额外下载 NVIDIA 运行库）。
3. ffmpeg 子进程负责解码/编码/封装，帧数据走管道；不使用任何 Python 运行时。
4. 推理跑在独立 worker 进程，崩溃不影响主界面。

## 后果

- 正面：安装体积极小、没有 pip/依赖地狱；单语言栈；DirectML 对 N/A/I 卡通用。
- 负面：DirectML 速度低于 CUDA/TensorRT（可接受，后续可加可选加速包）；Tauri 需要本机编译 MSVC 链接环境（P0 处理）；ONNX 只支持可导出的模型架构（见 ADR-0003）。
- 被否决的方案：
  - 纯 Rust 重写网络推理：工作量以年计，追不上新模型，画质无法保证。
  - 继续 PySide6 改造：违背用户“去 Python 碎文件”的目标；且 AGPL 传染性强。
  - Electron：体积大，违背轻量目标。

## 待验证（P0）

- `ort` 在 DirectML EP 下对 Real-ESRGAN、RIFE 的数值与速度。
- Windows 无管理员权限环境下 Rust 链接方案（MSVC Build Tools 需 UAC；否则评估 GNU 工具链 + MinGW）。
