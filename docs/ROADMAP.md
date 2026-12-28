# 路线图 · ROADMAP

> 每个阶段完成才有资格进入下一阶段；P0 不通过则整体方案回退。

## P0 · 可行性门禁（已通过 · 2026-12-29）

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

## P1 · 核心（已通过 · 2026-12-29）

- [x] `crates/core`：任务/预设/设置模型 + 推荐规则（工作区单测合计 56 通过）
- [x] `crates/engine`：probe、解码/编码管线、进度事件、取消/暂停、错误归类
- [x] `crates/inference`：模型校验/导入/下载（curl + sha256）、ORT 会话、tile、OOM 降档
- [x] `crates/worker`：独立推理进程与帧协议、超时与崩溃重启（已演练强杀 worker）
- [x] 验收：`10ve-cli run` 处理完整 3 秒 720p30 测试片（90 → 180 帧 5120×2880@60，2 分 39 秒）；进度、取消、暂停、崩溃恢复均有实测，详见 `docs/p1/P1-report.md`

> 结论：核心链路通过，进入 P2。遗留（不阻塞界面开发）：其余 6 个模型导出与哈希回填、预览帧、模型下载 URL。

**遗留模型清单（P4 打包前必须完成）**：`openproteus-2x`、`span-4x-nomos8k`、`animejanai-v3-sharp-2x`、`deh264`、`drunet`、`rife-4.22-lite`。
当前已验证 3 个：`realesrgan-x4plus`（实拍）、`esrgan-x4plus-anime`（动漫）、`rife-4.26`（补帧）。

## P2 · 界面（下一步）

- [ ] P2.0 静态界面稿：HTML 原型（空/已载入/处理中/完成 + 更多设置），**用户验收“好不好看、好不好用”**
  - 已产出：`prototype/index.html`（四态 + 更多设置 Sheet + 浅/深主题），说明见 `prototype/README.md`
  - 2026-12-29 按用户反馈修订：已载入页直说“高清放大 / 补帧 / 一起做”，同屏可选放大模型、补帧方案与预设；更多设置只留输出质量/速度/保存位置；95 项交互自测通过；**等待用户复核验收**
- [ ] 验证 Tauri 2 在本机 GNU 工具链能否构建；不能则给出替代壳方案或请用户批准安装 MSVC Build Tools
- [ ] Tauri 2 工程 + 设计系统 tokens + 基础组件（按 DESIGN.md）
- [ ] 主屏四态接入真实引擎（probe、推荐、run、进度、取消/暂停、完成对比）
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
