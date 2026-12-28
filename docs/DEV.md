# 开发流程 · DEV

## 1. 角色与节奏

- **项目总负责人（AI）**：负责技术选型、实现、文档、自测；每阶段交付可运行版本或截图给用户验收。
- **用户**：只给“好不好看、好不好用”的判断；不参与技术细节。
- 每轮先写清楚“这次要做什么、验收标准是什么”，完成后把结果写回 ROADMAP 与 CHANGELOG。

## 2. Git 规范

- 主分支 `main` 始终保持可构建（或文档级可用）。
- 功能分支：`feat/<short-name>`、`fix/<short-name>`、`docs/<short-name>`、`chore/<short-name>`、`poc/<short-name>`。
- 合并前 squash 或保留清晰提交均可；禁止把 `target/`、`node_modules/`、权重、临时文件提交进来。
- 提交信息：Conventional Commits，英文 subject 可，中文正文说明“为什么”。

示例：
```
feat(core): add preset schema with built-in presets
```
- 每个阶段结束打 tag：`v0.0.1-p0`、`v0.1.0-p1`…（P0 用预发布号）。
- 每日工作结束前提交一次（WIP 提交写 `wip(p0): ...` 标明未完成），保证可回滚。
- 不提交密钥、token、个人路径（日志/截图脱敏）。**不主动 push 到远端**，除非用户明确要求并给出仓库地址。

## 3. 文档规范

- `docs/` 下文档与代码同仓库、同提交更新；改架构必须先改 ADR/ARCHITECTURE 再改代码。
- 任何影响用户可见行为的改动都要写 CHANGELOG 的 `[Unreleased]`。
- 验证记录（POC 数据、基准、失败尝试）写 `docs/poc/`，带日期与命令。
- ADR 一经接受不修改正文，只能追加新 ADR 作废旧的。

## 4. 质量底线

- Rust：`cargo fmt` + `cargo clippy -- -D warnings`；核心逻辑（预设 schema、推荐规则、tile 计算）必须有单测。
- 前端：TypeScript strict；组件先写状态再写视觉。
- 每阶段提交前自查：能否从零复现（命令写进 README 或脚本）。
- 性能改动必须带前后数据；不自欺“感觉变快了”。

## 5. 环境速查（本机）

| 工具 | 位置/版本 | 说明 |
|---|---|---|
| Rust | `C:\Users\zxc\.cargo\bin`（stable，默认 msvc 主机） | 本机无 MSVC 链接器且无管理员权限，实际用 `cargo +stable-x86_64-pc-windows-gnu` 构建 |
| MinGW | `D:\tools\w64devkit\w64devkit\bin` | 便携 gcc 16.2；需在 PATH 最前；补了一个空 `libgcc_eh.a` 占位（w64devkit 未自带） |
| ORT 运行时 | `docs/poc/cache/ort-runtime/`（gitignored） | onnxruntime.dll(DirectML) + DirectML.dll，来自 `pip install onnxruntime-directml` 的 capi 目录 |
| Python | 3.13.14（本机） | 只用于模型导出/对照脚本，不是运行依赖；已装 torch 2.16.0+cpu、spandrel 0.4.2、onnx 1.24、onnxruntime-directml 1.24.4、onnxconverter-common 1.16、ncnn 1.0.20261020 |
| Node / npm | v22.23.4 / 10.9.9 | 前端构建（P2 起） |
| POC 二进制 | `spikes/ort-poc/target/release/{ort-poc,rife,pipe}.exe` | 构建：`cargo +stable-x86_64-pc-windows-gnu build --release` |
| ffmpeg | `%LOCALAPPDATA%\REAL-Video-Enhancer\bin\ffmpeg.exe` | POC 暂用；打包时改为随包或首次下载 |
| 参考安装 | `C:\Program Files (x86)\REAL Video Enhancer` | 上游 2.4.1 只读参考，不修改 |
| POC 缓存 | `docs/poc/cache/`（gitignored） | 导出的 onnx、测试视频 |
