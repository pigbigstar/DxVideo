# Changelog

格式参考 Keep a Changelog；版本号遵循语义化版本。

## [Unreleased]（P2 界面进行中）

### Added
- P2.0 静态界面稿 `prototype/`（`index.html` + `prototype.css` + `prototype.js` + 2 张演示图）：空 / 已载入 / 处理中 / 完成四态、更多设置 Sheet、浅色与深色主题、对比滑块与预设交互
- 按用户验收反馈重做已载入页：处理方式直说“高清放大 / 补帧 / 一起做”，同屏可选放大模型、补帧方案与预设（选择 / 另存为 / 重名提示 / 删除），卡片与面板实时显示输出尺寸、帧率与预计时间；“更多设置”收为输出质量、处理速度、保存位置；阶段文案与完成页标签同步更新
- 原型无头浏览器交互自测扩到 95 项全通过 + 补帧完整流程跑通（**待用户复核验收**）
- 同步修订 `docs/DESIGN.md`、`docs/PRD.md`（功能直白表述 + 模型/预设入口）

### 计划
- 界面稿验收后：验证 Tauri 2 + GNU 构建 → Tauri 2 工程接真实引擎
- 补齐其余 6 个模型（P4 打包前）

## [0.1.0] - 2026-12-29（P1 核心）

### Added
- Rust 工作区：`crates/core`、`crates/inference`、`crates/worker`、`crates/engine`、`crates/cli`
- `models/catalog.json`：9 个精选模型的唯一数据源；已验证 3 个（`realesrgan-x4plus`、`esrgan-x4plus-anime`、`rife-4.26`）
- `tenve-core`：模型目录、三张卡片内置预设 + 用户预设存储、推荐规则（分辨率/帧率/码率/内容提示）、设置、任务历史
- `tenve-inference`：ORT/DirectML 会话、分块超分（OOM 时 tile 减半并重建会话）、RIFE 插帧（64 对齐、边缘复制填充）、sha256 校验、本地导入、curl 下载 + 原子落盘
- `tenve-worker`：`10ve-worker` 独立进程与 `[u32 头长][u32 负载长][JSON][二进制帧]` 协议；单帧超时/崩溃自动重启并重试（上限 2 次）
- `tenve-engine`：ffprobe JSON 解析（含旋转校正、封面图排除）、解码 → [RIFE + 切镜守卫] → [分块超分] → libx264 编码管线、音频直通（不兼容编码转 AAC）、奇数尺寸 pad、进度/ETA、暂停/继续、取消清理半成品
- `tenve-cli`（`10ve-cli`）：`probe / run / presets list / models list|import|fetch / doctor`；`--dry-run`、`--json`、`--json-progress`；Ctrl+C 优雅取消
- 补帧最后一帧复制，使 2 倍帧率输出时长与音轨严格一致（90 帧 → 180 帧，而非 P0 的 179）
- 实拍模型 Real-ESRGAN x4plus 导出 ONNX fp16（36.3MB，PSNR 120dB 对照；512 tile 378.3ms）
- `scripts/build.sh`、`scripts/test.sh`；`docs/p1/P1-report.md` 验收报告；`rust-toolchain.toml` 固定 GNU 工具链

### Verified（实测）
- 完整 3 秒 720p30 测试片「两个都要」：90 → 180 帧，5120×2880@60fps，3.000s / 7.34MB，2 分 39 秒
- 480×270 45 帧 + AAC → 1920×1080 45 帧，AAC 原样保留（1.5s 对齐）
- 切镜：`cut_2s.mp4` 检测并跳过 1 处跨镜头插帧
- 取消：退出码 130，无半成品、无残留进程；暂停/继续：输出完整，耗时增加≈暂停时长
- worker 崩溃：任务中强杀 `10ve-worker.exe`，自动重启 1 次并成功完成
- 工作区单测 56 通过（core 24 / engine 19 / inference 11 / worker 2）
- 手工下载测试通过（本地 HTTP + curl + sha256）

### Known gaps
- 其余 6 个模型待导出验证；已验证模型尚无公开下载 URL（用 `models import`）
- 处理中的最新帧预览（JPEG）未做（留到界面阶段）
- OOM 降档路径未在真实爆显存下演练
- Tauri 2 / GNU 工具链构建可行性待 P2.0 验证

## [0.0.1] - 2026-12-29（P0 可行性门禁）

### Added
- 立项文档：PRD、架构、设计规范、模型清单、路线图、开发流程；ADR-0001 ~ 0003
- P0 超分链路：`spikes/ort-poc` 用 ort + DirectML 跑通 Real-ESRGAN anime ONNX
- 导出与对照脚本：`export_esrgan_onnx.py`、`check_esrgan_parity.py`、`export_rife_onnx.py`、`check_rife_parity.py`、`pad_ppm.py`、`rife_warp.py`、`convert_fp16.py`、`bench_dml_esrgan.py`、`bench_ncnn_esrgan.py`
- `docs/poc/P0-report.md`：环境结论、实测数据、复现命令
- `rife.rs` / `pipe.rs`：RIFE 插帧与最小端到端管线（90 帧 720p → 179 帧 5K@60fps，158s）
- 关键数据：ESRGAN fp16 512 tile 119.6ms（上游 ncnn 188.1ms）；RIFE 4.26 1280×768 29.0ms/帧，PSNR 100.28dB
- 根因记录：RIFE 4.26 需要 64 对齐输入；原版 `warplayer` 无法动态导出，已在 `scripts/poc/rife_warp.py` 重写
