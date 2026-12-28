# 路线图 · ROADMAP

> 每个阶段完成才有资格进入下一阶段；P0 不通过则整体方案回退。

## P0 · 可行性门禁（已通过 · 2025-12-29）

目标：证明“Rust + ONNX Runtime(DirectML) + ffmpeg”能达到上游质量与可用速度。

- [x] 环境就绪：Rust 工具链、ffmpeg、onnxruntime DirectML、测试视频
- [x] 导出 Real-ESRGAN x4plus-anime 为 ONNX，用 `ort`（DirectML）推理单帧（PSNR 92.39dB，512 tile 216ms；fp16 后 119.6ms）
- [x] 导出 RIFE 4.26 为 ONNX，插 1 帧（PSNR 100.28dB，1280×768 29.0ms/帧；要求 64 对齐 pad）
- [x] 最小管线：ffmpeg 解码 → [RIFE+切镜守卫] → 分块超分 → ffmpeg 编码，90 帧 720p → 179 帧 5K@60fps，158s
- [x] 对比报告写进 `docs/poc/P0-report.md`；上游 ncnn 基准 188.1ms/512tile vs DML fp16 119.6ms

> 结论：三条门禁全过，进入 P1。遗留（不阻塞 P1）：其余 7 个模型导出；Tauri 需 MSVC 或 GNU 构建方案。

**过关标准（三条全过）**
1. 同一帧超分输出 vs 上游 PyTorch 输出：PSNR ≥ 45dB（fp32 对照 fp16 允许微差）
2. 720p→1080p 的 DirectML 速度 ≥ 上游 ncnn 路径（记录实测 fps）
3. RIFE 24→48fps 能正常输出且切镜处无鬼影

**不过怎么办**：记录原因，评估 (a) 换模型/换 EP (b) 降级到“Tauri 壳 + 原 Python 后端”备选方案，找用户重新决策。

## P1 · 核心（下一步）

- [ ] `crates/core`：任务/预设/设置模型 + 推荐规则 + 单测
- [ ] `crates/engine`：probe、解码/编码管线、进度事件、取消/暂停、错误归类
- [ ] `crates/inference`：模型下载（sha256）、ORT 会话池、tile、OOM 降档
- [ ] `crates/worker`：独立推理进程与协议、崩溃重启
- 验收：命令行 `10ve-cli run` 能处理完整视频，日志与进度可用

## P2 · 界面

- [ ] Tauri 2 工程 + 设计系统 tokens + 基础组件
- [ ] 主屏四态（空/已载入/处理中/完成）
- [ ] 更多设置 Sheet（模型友名、倍率、质量、性能模式、预设）
- 验收：按 DESIGN.md 走查；用户主观验收“好看、好用”

## P3 · 打磨

- [ ] 前后对比滑块（截图/实时）
- [ ] 最近处理、打开文件夹
- [ ] 首次下载模型引导（进度 + 重试）
- [ ] 日志脱敏与“复制诊断信息”
- [ ] 启动速度、内存占用、DPI 适配

## P4 · 打包

- [ ] `tauri build` 出 MSI 与绿色版
- [ ] 干净 Win11 环境验证；图标、版本信息、安装目录
- [ ] 首次安装体积核算（不含模型）

## P5 · 开源发布

- [ ] 许可证最终确认（ADR-0002 pending）
- [ ] NOTICE（模型许可）、README 完善、截图
- [ ] GitHub Release 与构建脚本可复现
