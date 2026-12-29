# P2/P3 验收报告 · 桌面应用、硬件加速、绿色版

> 日期：2026-12-29 · 环境：Windows 11 x64 · RTX 3080 10GB · WebView2 159.0.4402.78 · Rust `stable-x86_64-pc-windows-gnu`（w64devkit）
> 复现命令都在仓库根目录执行；模型/运行库来自 `docs/poc/cache`（gitignored）。

## 1. 这一阶段做了什么

| 项 | 结果 |
|---|---|
| Tauri 2 在 GNU 工具链能否构建 | ✅ 可行：tauri 2.13.1 / tauri-runtime-wry / tao 0.38 / webview2-com 0.39 全部编过；首次冷编约数分钟，之后增量 ~25–30 秒 |
| 桌面应用 `apps/desktop` | ✅ `DxVideo.exe`（v0.2.0），纯静态 `ui/`（index.html + app.css + app.js），无 npm 构建；`window.__TAURI__` 直接调用命令与事件 |
| 接真实引擎 | ✅ probe/推荐、缩略图、start_run、进度、暂停/继续、取消、完成后对比、预设、设置、最近处理、打开文件夹/文件 |
| 默认走显卡 | ✅ 推理 DirectML；编码自动探测 NVENC → QSV → AMF → libx264 |
| 默认导出 MP4 | ✅ 输出容器 mp4 / `.mp4` / H.264 yuv420p / faststart |
| 绿色版 | ✅ `bash scripts/package.sh` → `dist/DxVideo-0.2.0-win-x64/`（274MB）+ 同名 zip（225.5MB，含全部 9 个已验证模型） |
| 端到端自测 | ✅ `node apps/desktop/tests/e2e.mjs`：开发布局 43/43、绿色版布局 43/43（含 9 个模型逐个跑通与“一起做”） |

## 2. 硬件编码实测

探测方式（`crates/engine/src/encoder.rs`）：`ffmpeg -f lavfi -i color=c=black:s=320x240:r=10:d=0.3 -frames:v 3 -c:v <enc> -pix_fmt yuv420p -f null -`。

| 编码器 | 本机结果 | 说明 |
|---|---|---|
| `h264_nvenc` | ✅ 可用，`auto` 最终选它 | 注意测试画面最小 320×240；用 128×128 探测会误判（NVENC 报尺寸下限） |
| `h264_qsv` | ❌ 不可用 | FFmpeg 返回 MFX 错误 -9（本机无 Intel 核显可用） |
| `h264_amf` | ❌ 不可用 | FFmpeg 带该编码器，但在 3080 上报错退出（无 AMD 显卡） |
| `libx264` | ✅（恒可用） | 仅当前面全不可用时回退 |

- 参数映射：x264 preset → NVENC `p1..p7`（ultrafast/superfast→p1，veryfast→p3，faster/fast→p4，medium→p5，slow/slower/veryslow→p7）；NVENC 用 `-rc vbr -cq <crf> -b:v 0`；QSV 用 `-global_quality <crf>`；AMF 用 `-rc cqp -qp_i/-qp_p <crf>`。
- 端到端：`dxvideo-cli run docs/poc/cache/cli_in_av.mp4 --card clarity --max-frames 5` 输出 1920×1080 5 帧，`doctor` 显示“视频编码 显卡编码（NVIDIA NVENC）”，摘要里出现“编码（显卡编码（NVIDIA NVENC））”。
- 桌面端：完成页副标题带“· 显卡加速”，`#doneSub.title` 为编码器中文名。

## 3. 桌面端到端自测（`apps/desktop/tests/e2e.mjs`）

做法：启动真实 `DxVideo.exe`（命令行带一个 160×90 / 16fps / 0.5s 的测试视频），打开 WebView2 远程调试端口，用 CDP 驱动界面点击并断言 DOM 状态与产物。

- 43 项断言覆盖：启动即载入、元信息、缩略图、硬件信息两行、模型列表（放大 7 个 + 自动、补帧 2 个 + 自动）、推荐角标、输出摘要含 MP4、设置面板、模型文件夹路径、诊断信息（含编码器/模型/版本且不含用户名）、卡片切换隐藏不相关配置行、预设跟随内置、另存为/删除用户预设、处理中阶段文案、按时间抽帧（preview_frame）、完成页输出信息与“显卡加速”、前后对比图加载、最近处理记录 + 真实缩略图、补帧与放大产物存在、ffprobe 核对放大产物为 `640×360 / 16fps / 8 帧`；6 个新增模型（SPAN / OpenProteus / AnimeJaNai / DeH264 / DRUNet / RIFE 4.22-lite）逐个在界面选中跑通并核对输出尺寸；以及“一起做”（放大 + 补帧）完整流程，ffprobe 核对产物为 `640×360 / 32fps / 16 帧`。
- 绿色版模式（`DXVIDEO_E2E_BUNDLED=1`，不设模型/运行库环境变量、数据目录为空）：43/43 通过，证明 `DxVideo.exe` 能从自身目录找到 `models/`、`onnxruntime.dll`、`DirectML.dll`、`dxvideo-worker.exe`、`WebView2Loader.dll`。

### 踩到的坑（都已解决/记录）

1. **`WebView2Loader.dll` 必须随包**：Tauri 的 release 目录里除了 exe 还有这个约 160KB 的引导库；绿色版漏拷它时，`DxVideo.exe` 会在 0.4 秒内静默退出（退出码 127）。`scripts/package.sh` 已带上。
2. **受限会话里 Chromium 渲染进程起不来**：在自动化工具的沙箱会话中启动 WebView2 应用时，浏览器进程/GPU 进程都在，但渲染进程不启动，窗口一片空白、CDP 的 `Runtime.evaluate` 超时；加 `--no-sandbox` 后正常。用资源管理器（explorer）启动同一套 exe（脱离沙箱作业）时界面正常渲染，说明**这是自动化环境的限制，不是产品缺陷**；e2e 脚本默认带 `--no-sandbox` 并已注释说明。
3. **环境变量名以数字开头**：旧名 `10VE_DATA_DIR` 在 Bash 里会被当成命令（POSIX 变量名不能数字开头），必须 `env 10VE_DATA_DIR=... cmd`；v0.3 改名 `DXVIDEO_*` 后不再有这个坑（旧名仍兼容读取）。
4. **`recent` 等命令要异步**：Tauri 2 的同步命令跑在主线程，里面调 ffmpeg 会卡住窗口事件循环；`bootstrap / probe_video / compare_images / preview_frame / recent / diagnostics` 都改成了 `async fn`。async 命令带 `State<'_>` 时必须返回 `Result<_, _>`。
5. **缩略图抽帧时间点**：`-ss 0.5` 对 0.5 秒以内的短视频会超时读到空帧，先 0.5s 再退回 0.0s。
6. 抽帧统一走 `ffmpeg ... -f image2pipe -vcodec mjpeg -` 管道直出，不再写 `cache/` 临时文件。

## 4. 绿色版

```
dist/DxVideo-0.2.0-win-x64/
  DxVideo.exe                     8.0MB   桌面应用（Tauri 2）
  dxvideo-worker.exe              0.6MB   推理进程
  dxvideo-cli.exe                 1.0MB   命令行
  WebView2Loader.dll           0.16MB  WebView2 引导库
  onnxruntime.dll             21.1MB   ONNX Runtime（DirectML）
  DirectML.dll                18.5MB   DirectML
  onnxruntime_providers_shared.dll
  models/esrgan_x4plus_fp16.onnx         36.3MB  实拍 4×
  models/esrgan_x4plus_anime_fp16.onnx    9.7MB  动漫 4×
  models/openproteus2x_fp16.onnx          1.2MB  实拍高画质 2×
  models/span4x_fp16.onnx                 0.9MB  实拍快速 4×（SPAN）
  models/animejanai_sharp2x_fp16.onnx     1.2MB  动漫锐利 2×
  models/deh264_fp16.onnx                15.1MB  去压缩块 1×
  models/drunet_fp32.onnx               130.6MB  通用降噪 1×（fp32）
  models/rife/rife426.onnx               22.8MB  质量优先补帧
  models/rife/rife422lite.onnx           19.6MB  速度优先补帧
  README.txt / NOTICE.txt
```

- 分发口径：FFmpeg 不随包分发（用户在 `%ProgramFiles%\FFmpeg`、程序目录或 PATH 提供；应用按 环境变量 → 设置 → exe 同目录 → 常见安装位置 → PATH 顺序查找）。
- 数据目录：`%LOCALAPPDATA%\DxVideo\`（`settings.json`、`presets.json`、`tasks.json`）；便携包里的模型/运行库优先于数据目录。

## 5. 已知限制（留到下一步）

- 9 个模型全部就绪；其中 `drunet` 因 fp16 转换失败保持 fp32（130.6MB），是绿色版体积的大头；发布前需复核 `openproteus-2x` 许可与 `animejanai-v3-sharp-2x` 的 CC BY-NC-SA 4.0（非商用）条款。
- 没有安装包（MSI/NSIS）：GNU 工具链 + 无 MSVC，首版以绿色版分发。
- “首次下载模型”引导未做（没有公开下载地址；绿色版直接内置已验证模型）。
- 启动约 4 秒（从进程启动到已载入页，含 WebView2 初始化，冷启动实测）；DPI 缩放、长时间运行内存、4K 以上视频的显存占用未系统实测。
- e2e 视频很小（160×90），只验证流程与产物规格，不代表性能；性能数据见 P1 报告。

## 6. v0.3（DxVideo 改名 / 整段对比 / 先看 2 秒 / 内置 FFmpeg）· 2026-12-29

| 项目 | 结果 |
|---|---|
| 改名 | 桌面 `DxVideo.exe`、工作区包 `dxvideo-*`、绿色版 `dist/DxVideo-0.3.0-win-x64/`；数据目录 `%LOCALAPPDATA%\DxVideo` 并在首次启动从 `%LOCALAPPDATA%\10VE` 复制三份 json（已用临时 LOCALAPPDATA 手工验证：复制成功、已有新文件不被覆盖、旧目录含 models 原样保留）；环境变量 `DXVIDEO_*`，旧 `10VE_*` 仍兼容读取 |
| 原模型名 | 模型下拉框：`中文名（原模型名）`，e2e 断言 `实拍通用 4× 放大（Real-ESRGAN x4plus）` 等 |
| 整段对比 | 两个 `<video>` 同步播放（WebView2 解码成功，未触发回退）；e2e 覆盖就绪、时间码、拖动时间轴到中间（前后同步）、上一帧/下一帧、播放/暂停、分界线键盘拖动；最近处理点开对比与返回 |
| 先看 2 秒 | e2e 覆盖：预览阶段文案、预览完成页文案与按钮、`%DATA%\preview\preview.mp4` 存在且时长 ≤2s、预览不写 tasks.json/最近处理、点“满意，处理整段视频”后输出完整视频（8 帧）并写入任务记录 |
| 内置 FFmpeg | 绿色版 `ffmpeg/ffmpeg.exe` + `ffmpeg/ffprobe.exe`（n8.1.4 GPLv3，`ffmpeg/COPYING.GPLv3.txt`）；绿色版 e2e 不设 `DXVIDEO_FFMPEG/FFPROBE`，诊断信息显示 `ffmpeg version n8` 证明用的是内置版本（系统 PATH 里是 n7.1.1） |
| 绿色版 | `bash scripts/package.sh` → `dist/DxVideo-0.3.0-win-x64/`（596MB）+ zip（349.8MB，模型 237MB + 两个 FFmpeg 可执行文件约 320MB + 运行库/应用） |
| 测试 | 工作区单测 61 通过 / 1 ignored（`cargo fmt`、`cargo clippy` workspace 与 desktop 零告警）；e2e 开发布局 **65/65**、绿色版布局 **65/65** |
| 许可 | `NOTICE` 写入 FFmpeg 版本、GPLv3、哈希与源码地址；`packaging/README.txt` 说明已内置 FFmpeg；模型清单未变，许可复查与替换建议见 `docs/MODELS.md` 第 7 节（待用户确认，未执行） |

## 7. v0.4（超采样 4×→2× / 模型精简 6 个）· 2026-12-29

| 项目 | 结果 |
|---|---|
| 超采样引擎 | `PipelineJob.out_scale` + `crates/engine/src/downscale.rs`（Lanczos3 可分离、按行并行，fp16→fp32 不改，RGB24）；4× 模型缩到 2× 输出 2560×1440；`job.validate` 校验整除；`run_pipeline` 开跑前拦最长边 >4096 并给中文提示；单测含尺寸、纯色保真、渐变单调性 |
| 界面 | 4× 模型显示「输出倍率」：自动（720p → 自动 2× 超采样，提示 `输出 2560×1440 · 4× 超采样到 2×（画面更干净）`）/ 4× 直出（5120×2880 超限时禁用开始/预览并提示）/ 2× 超采样；卡片结果与底部摘要同步；`start_run` 透传 `outScale`；CLI 新增 `--out-scale` |
| 模型 | 9 → 6：新增 `nomosuni-2x`（CC BY 4.0，SPAN 2×，16.1ms/512 tile，PSNR 57.07dB）、`modernspanimation-2x`（MIT，SPAN 2×，20.3ms，PSNR 57.23dB）；RIFE 4.26 官方源重导出逐字节一致；移除 5 个（realesrgan-x4plus / openproteus-2x / animejanai-v3-sharp-2x / drunet / rife-4.22-lite）；自动推荐与内置预设改到新模型 |
| 720p 报错根因 | 实测 `h264_nvenc` 喂 5120×2880 → `No capable devices found`，喂 4096×2304 正常；4× 输出 720p = 5120×2880 超出上限；现在自动超采样到 2× 解决 |
| e2e | 开发布局 **72/72**、绿色版 **72/72**（新增：输出倍率选项 auto,4,2,1、720p 自动超采样提示与摘要、4× 直出被拦、手动 2× 超采样、产物 2560×1440 · 4 帧；模型列表 6/2 项、原模型名断言、5 个放大模型逐个跑通） |
| 绿色版 | `dist/DxVideo-0.4.0-win-x64/`（418MB，模型 52MB + 内置 FFmpeg 等）与 zip（**187.0MB**，v0.3 为 349.8MB）；绿色版不设 FFmpeg 环境变量仍显示 `ffmpeg version n8` |
| 测试 | 工作区单测 64 通过 / 1 ignored（core 24、engine 27、inference 11、worker 2）；`cargo fmt`、clippy（workspace + desktop）零告警 |
