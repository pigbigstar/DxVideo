# 开发流程 · DEV

## 1. 角色与节奏

- **项目总负责人（AI）**：负责技术选型、实现、文档、自测；每阶段交付可运行版本或截图给用户验收。
- **用户**：只给“好不好看、好不好用”的判断；不参与技术细节。
- 每轮先写清楚“这次要做什么、验收标准是什么”，完成后把结果写回 ROADMAP、验收报告与 CHANGELOG。

## 2. Git 规范

- 主分支 `main` 始终保持可构建（或文档级可用）。
- 功能分支：`feat/<short-name>`、`fix/<short-name>`、`docs/<short-name>`、`chore/<short-name>`、`poc/<short-name>`。
- 合并前 squash 或保留清晰提交均可；禁止把 `target/`、`node_modules/`、权重、临时文件提交进来。
- 提交信息：Conventional Commits，英文 subject 可，中文正文说明“为什么”。

示例：
```
feat(core): add preset schema with built-in presets
```
- 每个阶段结束打 tag：`v0.0.1-p0`、`v0.1.0-p1`…
- 每日工作结束前提交一次（WIP 提交写 `wip(p1): ...` 标明未完成），保证可回滚。
- 不提交密钥、token、个人路径（日志/截图脱敏）。**不主动 push 到远端**，除非用户明确要求并给出仓库地址。

## 3. 文档规范

- `docs/` 下文档与代码同仓库、同提交更新；改架构必须先改 ADR/ARCHITECTURE 再改代码。
- 任何影响用户可见行为的改动都要写 CHANGELOG 的 `[Unreleased]`。
- 验证记录（POC 数据、基准、失败尝试）写 `docs/poc/` 或 `docs/p1/`，带日期与命令。
- `models/catalog.json` 是模型数据的唯一来源；`docs/MODELS.md` 是决策说明，两边同步改。
- ADR 一经接受不修改正文，只能追加新 ADR 作废旧的。

## 4. 质量底线

- Rust：`cargo fmt` + `cargo clippy -- -D warnings`（当前以 `cargo test --workspace` 为回归门禁；fmt/clippy 在 P2 前补齐）；核心逻辑必须有单测。
- 前端：TypeScript strict；组件先写状态再写视觉。
- 每阶段提交前自查：能否从零复现（命令写进 README 或脚本）。
- 性能改动必须带前后数据；不自欺“感觉变快了”。

## 5. 环境速查（本机）

| 工具 | 位置/版本 | 说明 |
|---|---|---|
| Rust | `C:\Users\zxc\.cargo\bin` | 默认 host 是 msvc，但本机无 MSVC 链接器且无管理员权限；`rust-toolchain.toml` 已把本仓库固定到 `stable-x86_64-pc-windows-gnu` |
| MinGW | `D:\tools\w64devkit\w64devkit\bin` | 便携 gcc 16.2；构建前放到 PATH 最前；已补一个空 `libgcc_eh.a` 占位 |
| 构建脚本 | `scripts/build.sh` / `scripts/test.sh` | 自动设置 PATH 与工具链，仓库根目录执行；`scripts/build-ffmpeg.sh` 自建精简 FFmpeg（见上），`scripts/test-ffmpeg-min.py` 格式回归 |
| 桌面构建 | `scripts/build-desktop.sh` / `run-desktop.sh` / `package.sh` | `build-desktop.sh` 先出 workspace 再出 `apps/desktop/target/release/DxVideo.exe`（并把 `dxvideo-worker.exe` 放到旁边）；`run-desktop.sh` 是开发启动（自动指向仓库内模型/运行库）；`package.sh` 生成 `dist/DxVideo-<版本>-win-x64/` 与同名 zip（复制 exe 时**别漏 `WebView2Loader.dll`**，漏了会静默退出 127） |
| ORT 运行时 | `docs/poc/cache/ort-runtime/`（gitignored） | `onnxruntime.dll` + `DirectML.dll`（开发缓存里保留 DirectML.dll；v0.8 起绿色版不再分发它，ONNX Runtime 会自动回退 Windows 10 1903+ 系统自带的 `C:/Windows/System32/DirectML.dll`）；开发时用 `--runtime` 指向 `onnxruntime.dll`，正式安装放 `%LOCALAPPDATA%\DxVideo\runtime\` |
| ffmpeg / ffprobe（随包内置） | `vendor/ffmpeg/bin/`（gitignored，由 `bash scripts/build-ffmpeg.sh` 自建的精简 FFmpeg 8.1） | 只保留 DxVideo 用到的能力：全部内置解码器/demuxer、AV1 软解（libaom-av1，内置 `av1` 仅为硬件外壳已禁用）、libx264、h264_nvenc/qsv/amf、aac/png/mjpeg/rawvideo/wrapped_avframe/pcm_s16le（null 复用器的全量解码校验 `-f null -` 需要）、mp4/mov/rawvideo/image2/image2pipe/null、协议 file/pipe/fd（FFmpeg 8 的 `-i -` 映射到 `fd:`）、lavfi 输入、必要滤镜（scale/pad/format/color/aresample/aformat/null/anull）；不含其余外部编码库、网络、SDL/Vulkan/OpenCL、硬件解码器。v0.8 起：`ffmpeg.exe` 用 `--enable-small -Os` 重编（17.3MB）；`ffprobe.exe` 是另编的极简探测版（`--disable-everything --enable-demuxers --enable-parsers --enable-ffprobe`，仅额外启用 flv/h263/msmpeg4/rv* 少量解码器以读出 FLV1 等无容器尺寸的宽高，5.2MB；输出字段与完整版一致，仅缺 `pix_fmt` 等可选字段）。两个 exe 合计约 22.5MB（原 56MB，完整版 322MB）。`scripts/package.sh` 默认打包它（`DXVIDEO_PACKAGE_FFMPEG` 可指向完整版覆盖）。`bash scripts/build-ffmpeg.sh [--force|--clean]` 幂等重建（固定版本 + sha256；需 w64devkit、curl、unzip、git、perl——找不到时用 Git for Windows 自带的，`DXVIDEO_PERL` 可指定）。格式回归：`python scripts/test-ffmpeg-min.py`（140 项，新增各样本 `-f null -` 全量解码校验与截断文件拦截用例） |
| ffmpeg / ffprobe（开发/测试素材） | `docs/poc/cache/ffmpeg/bin/`（完整版 BtbN `ffmpeg-n8.1-win64-gpl-8.1.zip`，sha256 见 NOTICE） | 开发脚本（`run-desktop.sh` 等）与 e2e 生成测试素材（`testsrc2` / `sine` 滤镜，精简版没有）默认指向它。跑 e2e 时可设 `FFMPEG` / `FFPROBE` / `DXVIDEO_E2E_GEN_FFMPEG` 分别指定被测应用用的 ffmpeg、ffprobe 与生成素材用的 ffmpeg（例如把前两个指向 `vendor/ffmpeg/bin` 验证精简版）。也可用 `--ffmpeg` / `--ffprobe` 或环境变量覆盖 |
| Python | 3.13.14（本机） | 只用于模型导出/对照脚本，不是运行依赖；已装 torch 2.16.0+cpu、spandrel 0.4.2、onnx、onnxruntime-directml、onnxconverter-common、ncnn |
| Node / npm | v22.23.4 / 10.9.9 | 只用于自测脚本（`apps/desktop/tests/e2e.mjs`），界面本身是纯静态 HTML/CSS/JS，无 npm 构建 |
| Tauri / WebView2 | tauri 2.13（GNU 工具链可编） | 桌面应用在 `apps/desktop/`（自带 `[workspace]`，不参与根 workspace）；本机 WebView2 运行时 159.x 已装 |
| 模型资产（开发） | `docs/poc/cache/`（gitignored） | `nomosuni2x_fp16_u8.onnx`、`realplksr_webphoto_fp16_u8.onnx`、`animevideov3_512_fp16_u8.onnx` + `..._ds2.onnx`、`animejanai_sharp2x_fp16_u8.onnx`、`rife/rife426_fp16w_u8.onnx`（v0.8 的 5 个 + 1 个变体，均「权重 fp16 存储 + fp32 计算 + 尾部 u8 NHWC 输出」）；用 `--models-dir docs/poc/cache`。旧版 fp32/fp16 模型推理层仍兼容（`OutMode::F32Chw` 老路径） |
| 模型资产（正式） | `%LOCALAPPDATA%\DxVideo\models\` | 与 catalog 的 `file` 相对路径一致 |
| 参考安装 | `C:\Program Files (x86)\REAL Video Enhancer` | 上游 2.4.1 只读参考，不修改 |

> 构建命令（Git Bash）：`bash scripts/build.sh` → 产物 `target/release/dxvideo-cli.exe` 与 `target/release/dxvideo-worker.exe`（必须两个一起存在；CLI 默认在同目录找 worker）。

## 6. 工作区结构（P1 起）

```
Cargo.toml                 workspace 根
rust-toolchain.toml        固定 GNU 工具链
crates/
  core/        dxvideo-core      领域模型：catalog、preset、recommend、media、settings、task
  inference/   dxvideo-inference 推理：runtime、upscale（分块+OOM 降档）、interp（RIFE）、models（校验/导入/下载）
  worker/      dxvideo-worker    协议 + 客户端 + 二进制 dxvideo-worker
  engine/      dxvideo-engine    probe、output、control、progress、pipeline、verify
  cli/         dxvideo-cli       二进制 dxvideo-cli
apps/desktop/               dxvideo-desktop    Tauri 2 桌面应用（独立 [workspace]）
  src/main.rs               全部 Tauri 命令：bootstrap / pick_video / probe_video / enhance_frame / compare_images /
                            preview_frame / start_run / pause_run / resume_run / cancel_run / settings / presets / recent …
  ui/                       界面（index.html + app.css + app.js，window.__TAURI__ 直接调用，无打包步骤）
  capabilities/default.json 允许主窗口使用的核心权限
  tests/e2e.mjs             端到端自测（驱动真实 exe + WebView2 远程调试；`DXVIDEO_E2E_BUNDLED=1` 可测绿色版）
packaging/README.txt        绿色版包内说明
dist/                       打包产物（gitignored）
models/catalog.json         5 个模型（全部 verified：nomosuni-2x / realplksr-webphoto-4x / animevideov3-4x / animejanai-v3-sharp-2x（NC 非商用）/ rife-4.26）
scripts/build.sh, test.sh   构建与回归；build-desktop.sh / run-desktop.sh 桌面应用
docs/p1/P1-report.md        P1 验收报告（实测数据与复现命令）
spikes/ort-poc/             P0 遗留 POC，仅作参考，不参与 workspace 构建
```

## 7. 命令行速查（P1 起；v0.9.0 与界面能力对齐）

```bash
C=docs/poc/cache; B=target/release/dxvideo-cli.exe
$B doctor --runtime "$C/ort-runtime/onnxruntime.dll" --models-dir "$C"
$B probe "$C/sample_720p30.mp4" --json
$B models list --models-dir "$C"
$B presets list
$B run "$C/sample_720p30.mp4" --dry-run --target-fps 60 --models-dir "$C"
$B run "$C/sample_720p30.mp4" --card both --out "$C/out.mp4" \
   --models-dir "$C" --runtime "$C/ort-runtime/onnxruntime.dll"
$B run "$C/sample_720p30.mp4" --upscale-model nomosuni-2x --out-height 1080 \
   --out "$C/out1080.mp4" --models-dir "$C" --runtime "$C/ort-runtime/onnxruntime.dll"
$B batch jobs.txt --models-dir "$C" --runtime "$C/ort-runtime/onnxruntime.dll" --json-progress --json-out report.json
```

- 不写 `--card` / `--preset` / 模型选项：按推荐规则自动选卡片（不足 60 帧的源 `target_fps = 60`，理由“现在每秒 X 帧，补到每秒 60 帧后动作更顺滑”；`--content live` / `anime` 影响选模型）。`--target-fps <1-240>` 按输出时间网格真实补帧（24/25/30 → 60），不写时保留默认 2× 模式；`--dry-run` 与 JSON `plan` 里的尺寸 / 帧率 / 帧数 / 理由与实际输出一致。
- `--upscale-model <id|none|auto>`、`--interp-model <id|none|auto>`：明确指定超分 / 补帧模型；只写一个即只做该步骤（`none` 为明确不做）。`--out-scale <N>`：强制输出倍率（4× 模型可设 4 / 3 / 2 / 1；3 = 4K 超采样）。`--out-size 1920x1080` / `--out-height 1080`：等比直出标准分辨率（与 `--out-scale` 三选一；引擎按目标挑能满足它的最小内部倍率，模型输出后 Lanczos3 缩到目标，一次编码完成）。
- `--verify full|basic|off`（默认 `full`）：写出后自动校验分辨率 / 帧率 / 时长 / 音轨存在与音画同步 + `-f null -` 全量解码帧数；失败删除半成品并报 `verify_failed`，原素材不动。`basic` 只探测不完整解码；`off` 仅供调试。
- `--json`：stdout 输出 JSON（单视频一行；批量逐行事件），非 ASCII 一律 `\uXXXX` 转义，PowerShell 5.1 可直接 `ConvertFrom-Json` 还原中文；同时自动启用 JSON 进度（stderr，每行带 `type` 与进度字段，不再混中文文本）。`--json-progress` 可单独开启进度 JSON 行；`--json-out <文件>`：UTF-8 无 BOM 报告。事件 / 报告均带 `type`（`plan` / `result` / `error` / `progress` / `item_progress` / `item_result` / `batch_start` / `batch_result` / `probe` / `models` / `doctor` / `presets`）。错误码 `code`：`usage` / `input_not_found` / `probe_failed` / `unsupported` / `cancelled` / `pipeline_failed` / `ffmpeg_failed` / `inference_failed` / `output_failed` / `verify_failed` / `io_error` / `output_exists`。
- `batch <清单>`：`.txt` 每行一个路径（`#` 注释，相对清单目录）或 `.json`（数组或 `{jobs|inputs|videos}`，条目字段 `input|path|video`、`out|output`、`out_dir|output_dir`、`id`）；状态文件默认与清单同目录的 `<清单名>.state.json`（`--state` 可指定）；已完成（状态 done 且输出存在）自动跳过，失败重试 `--retry N`（默认 1，仅可重试错误），无记录但输出已存在的先校验、通过才收编、不通过报错并提示 `--force`，`--force` 强制重跑覆盖。
- 环境变量：`DXVIDEO_FFMPEG`、`DXVIDEO_FFPROBE`、`DXVIDEO_ORT_DLL`、`DXVIDEO_MODELS_DIR`、`DXVIDEO_WORKER`、`DXVIDEO_DATA_DIR`（同时兼容读取旧名 `10VE_*`）。
- 便携版路径优先：直接运行绿色版里的 `dxvideo-cli.exe` 时，模型 / ffmpeg / worker / onnxruntime.dll 先找 exe 同目录（`models/`、`ffmpeg/`、`dxvideo-worker.exe`、`onnxruntime.dll`），找不到才看设置文件与 `%LOCALAPPDATA%\DxVideo`（`crates/core/src/paths.rs`，桌面端同样使用）。
- 设置文件：`%LOCALAPPDATA%\DxVideo\settings.json`（目前命令行只读，以后界面写）。
- `--encoder <auto|nvenc|qsv|amf|x264>`：视频编码器，默认 `auto`（依次探测 NVENC → QSV → AMF，都不行回退 libx264）。导出始终 MP4。
- **QA 钩子（不写进帮助，仅供验收脚本）**：`--qa-cancel-after-ms N`、`--qa-pause-after-ms N`、`--qa-resume-after-ms N`；用于验证取消清理半成品、暂停/继续。
- 手工下载测试：`cargo test -p dxvideo-inference download_local_http -- --ignored --nocapture`（需要 python 与 curl）。

## 8. 桌面应用（P2）

```bash
bash scripts/build-desktop.sh          # 产物 apps/desktop/target/release/DxVideo.exe
bash scripts/run-desktop.sh            # 开发方式启动（仓库内模型/运行库）；可带视频路径参数
apps/desktop/target/release/DxVideo.exe "D://Videos//a.mp4"   # 正式方式：也可把视频拖到 exe 上
bash scripts/build-ffmpeg.sh          # 自建精简 FFmpeg -> vendor/ffmpeg/bin（打包用；gitignored）
python scripts/test-ffmpeg-min.py      # 精简 FFmpeg 格式回归（13 种容器/编码 × 探测/抽帧/PNG/MJPEG/转码/音频 copy/全量解码校验 + 编码器自检 + 解码器覆盖）
node apps/desktop/tests/e2e.mjs        # 端到端自测（约 2 分钟，157 项断言 + 截图；含一页工作台、拖时间轴选帧与自动重算、显式模型/补帧/输出倍率、放大预览（滚轮缩放/平移/放大镜/大图模式）、4 个放大模型逐帧跑通、整段补帧（补到 60 帧）/放大/一起做、720p 4× 默认 3× 超采样 3840×2160（4K）、手动 2× 超采样 2560×1440、4:3 画幅、关于许可、右键菜单禁用、最近处理清空）
# 用精简 FFmpeg 跑被测应用（测试素材仍由完整缓存生成）
FFMPEG="D:/AI-project/10VideoEnhancer/vendor/ffmpeg/bin/ffmpeg.exe" FFPROBE="D:/AI-project/10VideoEnhancer/vendor/ffmpeg/bin/ffprobe.exe" \
  node apps/desktop/tests/e2e.mjs
bash scripts/package.sh                # 绿色版：dist/DxVideo-<版本>-win-x64/ 与同名 zip（默认内置 vendor/ffmpeg/bin 精简 FFmpeg）
DXVIDEO_E2E_BUNDLED=1 DXVIDEO_E2E_APP="D:/AI-project/10VideoEnhancer/dist/DxVideo-0.9.0-win-x64/DxVideo.exe" \
  DXVIDEO_E2E_DIR="C:/Users/zxc/AppData/Local/Temp/dxvideo-e2e-pkg" node apps/desktop/tests/e2e.mjs   # 验证绿色版（用包内精简 FFmpeg）
```

- 界面文件改动**要重新 `cargo build --release`**（Tauri 把 `ui/` 内嵌进 exe，没有热更新）。
- 数据目录默认 `%LOCALAPPDATA%\DxVideo\`：`models/`（按 catalog 的 `file` 相对路径放）、`runtime/onnxruntime.dll`（DirectML.dll 可选，缺失时用系统自带）、`settings.json`、`presets.json`、`tasks.json`、`preview/`（单帧对比与回退抽图的临时 PNG：`frame_<seq>_{before,after}.png`、`cmp_<seq>_{before,after}.png`，每次调用清理旧文件）。首次启动会自动从旧 `%LOCALAPPDATA%\10VE` 复制三份 json（不覆盖已有文件）。
- 运行时路径解析顺序：环境变量（`DXVIDEO_MODELS_DIR` / `DXVIDEO_ORT_DLL` / `DXVIDEO_WORKER` / `DXVIDEO_FFMPEG` / `DXVIDEO_FFPROBE` / `DXVIDEO_DATA_DIR`）→ settings → exe 同目录（`models/`、`onnxruntime.dll`、`dxvideo-worker.exe`）→ exe 同目录的 `ffmpeg/`（内置 FFmpeg）→ 常见安装位置（`%ProgramFiles%\FFmpeg` 等）→ 数据目录默认值 → PATH。
- 一页工作台：`#viewer[data-view]` 三视图 `frame`（帧对比）/ `proc`（处理中）/ `result`（整段结果）。帧视图：`enhance_frame({ input, time, upscaleModel, outScale })` → `FrameView { beforePath, afterPath?, inWidth, inHeight, outWidth, outHeight, frameIndex, time, model?, modelScale, outScale, elapsedMs, seq }`；`upscaleModel: null`（补帧）只返回原片 PNG；输出倍率非法/超 4096 返回中文错误。`seq` 单调递增，前端用 `?v=<seq>` 破缓存；换放大模型/输出倍率/补帧会自动重算当前帧（`scheduleEnhance` + token 作废旧请求）。方案栏三项显式选择（放大模型「不放大」+ 模型、补帧「不补帧」+ 补到 60 帧），前端派生 `card` 传给后端；打开视频时 `probe_video` 的 `recommendation` 返回 `needsClarity / needsSmoothness / suggestedUpscaleModel / suggestedInterpModel`，前端据此预选具体模型（无「自动」选项、无预设）。
  - 后端实现：`extract_frame_rgb`（ffmpeg `-ss t -i in -frames:v 1 -f rawvideo -pix_fmt rgb24 pipe:1`，校验字节数）→ 预览专用常驻 worker（`PreviewState.worker`，key 含模型路径/倍率/tile，换模型先停旧 worker 再起新的；`request_timeout=120s`）→ 可选 `downscale_rgb_to`（超采样，支持 4/3 这类任意比例）→ `write_png_from_rgb` 写 PNG；同一帧（`input + time.to_bits()`）复用解码结果（`PreviewState.cache`）。`start_run` 开始时释放预览 worker 显存。
  - 原片与结果都通过资源协议（`allow_asset`）直接读本地 PNG，不再走 base64；CSS 不再给任何对比层加 `filter`；舞台 `--ar` 取视频真实宽高比。
  - 放大预览（纯前端，都在 `apps/desktop/ui/app.js`）：缩放平移状态 `frame.k/tx/ty` 写到 `#frameBox` 的 CSS 变量 `--k/--tx/--ty`，作用在内层 `.frame-zoom`；裁剪在外层 `.frame-layer-before` 的 `clip-path`（`--pos`），所以两侧共用一个视野、分界线始终按屏幕比例切分。`setZoom(k,{anchor})`（光标为锚，1–8×）、`zoomToFit()`、`zoomToActual()`（1:1 = `outWidth / 舞台宽`）、`zoomStep(dir)`、`panBy(dx,dy)`；滚轮缩放 / 分界线热区 ±10px 优先 / 放大后拖动平移；`app.loupe` 放大镜浮窗（背景图同用 `frame_<seq>_{before,after}.png?v=<seq>`，按同一 `--k/--tx/--ty` 算 `background-position`，滚轮切 2×/3×/4×）；`app.big` 大图模式隐藏右侧方案栏。
- 整段对比播放器：结果视图用两个静音 `<video>` 同步播放原片与结果，资源协议按文件放行（`asset_protocol_scope().allow_file`，不放开整个磁盘）；若 WebView2 解码失败自动回退到 `compare_images({ input, output, time, inFps, outFps })` 逐帧抽无损 PNG（按 fps 对齐同一帧；`#compare.is-frames`）。
- 超采样：`PipelineJob.out_scale` 指定最终输出倍率（4× 模型可设 4 / 3 / 2 / 1；3 = 4K 超采样），引擎在放大后用 Lanczos3 缩小到任意比例（`crates/engine/src/downscale.rs` 的 `downscale_rgb_to`），输出最长边超过 4096 时在开跑前报中文错误；界面「输出倍率」规则：默认模型直出；直出超过 4096 时默认退到不超限的最高倍率（720p×4 → 5120×2880 超限 → 3× 超采样 3840×2160（4K）；1080p×4 → 2× 3840×2160），超限选项置灰；切换模型时重算默认。
- 补帧：`InterpModelConfig.target_fps = Some(60.0)`（桌面端固定；CLI / 旧预设 `target_fps: None` 仍按 `fps_multiplier = 2` 的 2× 行为）。引擎按输出时间网格调度：`k_i = round(i × out_fps / src_fps)`，源帧输出到 `k_i`，源帧之间 `gap - 1` 帧按 `timestep = j / gap` 调 RIFE（24→60 为 3/2 帧交替、timestep 1/3·2/3·0.5）；切镜时不跨镜头插值（重复当前帧）；末尾重复最后一帧补齐到 `round(N × ratio)` 帧，时长与音轨对齐；源帧率 ≥ 目标时 `ratio = 1` 逐帧直通。
- 推理固定走显卡（DirectML）；视频编码默认 `auto`（NVENC/QSV/AMF 优先），界面“更多设置 → 关于 → 加速”显示实际结果。
- 窗口是独立应用而非浏览器页：`tauri.conf.json` 设 `browserAcceleratorKeys: false`（禁用刷新/打印等浏览器快捷键），`main.rs` 启动时通过 `with_webview` 设 `AreDefaultContextMenusEnabled(false)`（去掉 WebView2 默认右键菜单），前端另有 `contextmenu` 兜底 `preventDefault`。
- 自测脚本说明：它用 WebView2 远程调试（`--remote-debugging-port`）驱动界面；在受限的自动化会话里 Chromium 渲染进程沙箱起不来（窗口白屏），所以测试默认带 `--no-sandbox` 启动；**正常双击启动不需要该参数**。若在普通桌面会话里运行想要更贴近真实，可设 `DXVIDEO_E2E_WV2_ARGS=""`。

## 9. 已知约束与下一步

- 推理 worker 是独立进程；别在 CLI 运行中手动结束它（除非是在测崩溃恢复）。
- 单帧请求超时默认 180s；`--timeout` 可调。取消/暂停在帧边界生效（通常 1 秒内）。
- Tauri 2 官方只写 MSVC，但实测 GNU 工具链可编可跑（`bundle.active=false`，不出安装包；打包放 P4）。
- 界面是纯静态文件，不做 npm 构建；改完 `ui/` 记得重编 exe。
- 前端设计先经过静态原型（`prototype/`）确认观感，再落到 `apps/desktop/ui/` 接真实引擎。
