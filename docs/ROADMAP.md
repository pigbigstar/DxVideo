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
- [x] 验收：`dxvideo-cli run` 处理完整 3 秒 720p30 测试片（90 → 180 帧 5120×2880@60，2 分 39 秒）；进度、取消、暂停、崩溃恢复均有实测，详见 `docs/p1/P1-report.md`

> 结论：核心链路通过，进入 P2。遗留（不阻塞界面开发）：其余 6 个模型导出与哈希回填、预览帧、模型下载 URL。

**遗留模型清单（P4 打包前必须完成）**：`openproteus-2x`、`span-4x-nomos8k`、`animejanai-v3-sharp-2x`、`deh264`、`drunet`、`rife-4.22-lite`。
当前已验证 9/9 全部就绪：`realesrgan-x4plus`、`esrgan-x4plus-anime`、`openproteus-2x`、`span-4x-nomos8k`、`animejanai-v3-sharp-2x`、`deh264`、`drunet`、`rife-4.26`、`rife-4.22-lite`。

## P2 · 界面（下一步）

- [x] P2.0 静态界面稿：HTML 原型（空/已载入/处理中/完成 + 更多设置），按用户反馈修订（“高清放大 / 补帧 / 一起做” + 同屏选模型与预设），95 项交互自测通过
- [x] 验证 Tauri 2 在本机 GNU 工具链可编可跑（tauri 2.13 / tao / webview2-com 全部编译通过，WebView2 159 已装）
- [x] Tauri 2 工程 `apps/desktop` + 设计系统 tokens + 基础组件（按 DESIGN.md；界面为纯静态 HTML/CSS/JS）
- [x] 主屏四态接入真实引擎（probe、推荐、run、进度、取消/暂停、完成对比、预设、设置、最近处理）
- [x] 硬件加速：推理 DirectML；编码默认显卡（NVENC → QSV → AMF → x264 回退）；导出固定 MP4
- [x] 桌面端到端自测 `apps/desktop/tests/e2e.mjs`：补帧 + 放大 + 9 个模型逐个跑通 + 一起做，43 项断言；正常双击启动渲染正常（已在 explorer 启动验证）
- 验收：按 DESIGN.md 走查；用户主观验收“好看、好用”（用户已授权自主推进，不再停等）

## P3 · 打磨（进行中）

- [x] 前后对比滑块（完成页真实前后帧对比，拖动/键盘可调）
- [x] v0.3：完成页升级为**整段视频对比**（两个 `<video>` 同步播放 + 时间轴 + 逐帧 + 空格播放；解码失败回退抽帧）；最近处理可点开对比
- [x] v0.5：**一页工作台**（空状态 + 工作台两屏；帧对比 / 处理中 / 结果在同一页切换）；**拖时间轴选帧 + 无损单帧滑块对比**（`enhance_frame`：原始分辨率 PNG、无滤镜、按真实画幅、适应 / 1:1；换模型/倍率自动重算）；移除“先看 2 秒效果”；`compare_images` 改无损 PNG 并按 fps 对齐
- [x] v0.6：**单帧放大预览**——滚轮缩放（光标为锚，1×–8×）+ 拖动平移 + `适应 | 1:1 | − | 百分比 | +`、双击切换、键盘 `+ - 0`；**放大镜**（跟随光标，左原片 / 右处理后同局部，滚轮切 2×/3×/4×）；**大图模式**（隐藏方案栏，Esc 退出）；放大后分界线仍按屏幕比例切分且两侧对齐
- [x] 最近处理、打开文件夹：真实缩略图 + 打开所在文件夹
- [x] 处理中显示当前进度的画面（约每秒抽帧刷新）
- [~] 模型缺失提示已做（界面提示 + 禁用开始 + 模型文件夹入口）；“首次下载引导”随 P4 模型下载地址一起做
- [x] 诊断信息脱敏 + “复制诊断信息”
- [~] 启动约 4 秒到已载入页（含 WebView2 初始化，2026-12-29 实测）；内存占用与 DPI 缩放适配待实测
- [x] `cargo fmt` / `cargo clippy` 零告警（workspace + desktop）

## P4 · 打包（进行中）

- [x] 绿色版：`scripts/package.sh` → `dist/DxVideo-0.2.0-win-x64/`（274MB）与 zip（225.5MB），内置全部 9 个已验证模型 + ORT/DirectML + WebView2Loader + worker + CLI
- [x] v0.3 绿色版：改名为 `DxVideo-0.3.0-win-x64/`，**内置 FFmpeg**（BtbN n8.1.4 GPLv3 构建，`ffmpeg/ffmpeg.exe` + `ffmpeg/ffprobe.exe` + `ffmpeg/COPYING.GPLv3.txt`），用户无需再安装 FFmpeg
- [x] v0.4 绿色版：`DxVideo-0.4.0-win-x64/`，模型精简为 6 个全开源可商用模型（zip 体积明显减小）；新增 4×→2× 超采样，解决 720p×4 超出编码上限报错
- [x] v0.5 绿色版：`DxVideo-0.5.0-win-x64/`，一页工作台 + 单帧对比；绿色版布局 e2e 通过
- [x] v0.6 绿色版：`DxVideo-0.6.0-win-x64/`，**内置自建精简 FFmpeg 8.1**（`scripts/build-ffmpeg.sh`：保留全部解码器/demuxer + libx264 + libaom AV1 软解 + NVENC/QSV/AMF + AAC/PNG/MJPEG，两个 exe 322MB → 约 56MB），zip 187.1MB → 约 待填MB；`scripts/test-ffmpeg-min.py` 123 项格式回归全过
- [x] 绿色版验证：`DXVIDEO_E2E_BUNDLED=1` 模式 e2e 通过（空数据目录下从 exe 同目录找到模型/运行库/worker；v0.4 72/72，v0.5 135/135）
- [ ] 安装包（MSI/NSIS）：GNU 工具链 + 无 MSVC，暂缓；首版以绿色版分发
- [~] 干净环境验证：用空数据目录 + 绿色版模拟通过；尚未在另一台/重装系统上验证
- [x] 体积核算：解压 274MB（其中模型 237.4MB、ORT+DirectML 39.6MB），zip 225.5MB；大头是 DRUNet fp32 130.6MB（fp16 转换失败）

## P5 · 开源发布（进行中）

- [x] 许可证最终确认：MIT（ADR-0004）；`LICENSE`、`NOTICE` 已就位
- [x] v0.3 改名 **DxVideo**（包名 / exe / 数据目录 / 环境变量，旧数据与旧环境变量兼容）；模型下拉框附原模型名
- [x] README 完善（含 4 张真实界面截图 `docs/images/`）与来源声明
- [x] 构建脚本可复现：`scripts/build.sh`、`build-desktop.sh`、`test.sh`、`package.sh`、e2e
- [ ] 上传 GitHub 并打 Release（等用户提供仓库地址/代为执行）
- [x] v0.4 模型清单最终确认并落地（6 个）：`nomosuni-2x`（CC BY 4.0）、`span-4x-nomos8k`（CC BY 4.0）、`modernspanimation-2x`（MIT）、`esrgan-x4plus-anime`（BSD-3）、`deh264`（CC BY 4.0）、`rife-4.26`（MIT，官方源）；移除 `realesrgan-x4plus`、`openproteus-2x`、`animejanai-v3-sharp-2x`、`drunet`、`rife-4.22-lite`
- [x] v0.4 超采样：引擎 `out_scale` + Lanczos3 下采样 + 4096 上限守卫；界面「输出倍率」自动/直出/2× 超采样；CLI `--out-scale`
- [x] v0.5 一页工作台与单帧对比：`enhance_frame` 常驻预览 worker + 无损 PNG 原片/结果 + 去滤镜 + 真实画幅 + 1:1 缩放；选帧自动重算；移除“先看 2 秒效果”
- [x] v0.6 单帧放大预览（缩放/平移/放大镜/大图模式）+ 精简内置 FFmpeg（可复现构建脚本、固定版本与 sha256、格式回归脚本、NOTICE 与许可更新）
