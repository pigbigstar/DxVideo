# Changelog

格式参考 Keep a Changelog；版本号遵循语义化版本。

## [0.9.0] - 2027-01-02（命令行与界面能力对齐 · AI 批量生产 · 输出自动校验）

### Added
- CLI 输出尺寸直出：`--out-size 1920x1080` / `--out-height 1080`（按源宽高比算另一边、取偶数），与 `--out-scale` 三选一。引擎新增 `PipelineJob.out_size`（`OutputSize`）：按目标尺寸挑能满足它的最小模型倍率，模型内部输出后用 Lanczos3 缩到目标尺寸，一次编码直出，不再“整数倍超分后再二次编码”；`validate()` 校验偶数、≤4096、与 `out_scale` 互斥且需要超分模型。
- CLI 明确指定模型：`--upscale-model <id|none|auto>`、`--interp-model <id|none|auto>`（只写一个即只做该步骤），保留自动推荐 / 预设 / `--card`。
- CLI 批量：`batch <清单> [--retry N] [--state 文件] [--force]`。清单支持 `.txt`（每行一个路径、`#` 注释）与 `.json`（数组或 `{jobs|inputs|videos}`，条目支持 `input/out/out_dir/id`）；逐视频状态写入 `<清单名>.state.json`（原子写）：已完成且输出存在的直接跳过，失败仅对可重试错误重试（默认 1 次），无记录但输出已存在的先校验、通过才收编、不通过报错并提示 `--force`；逐项事件 `item_result` 与最终 `batch_result` 汇总。
- 结构化 JSON 输出：`--json`（stdout 单行，非 ASCII 一律 `\uXXXX` 转义，Windows PowerShell 5.1 可直接 `ConvertFrom-Json` 还原中文）、`--json-progress`（stderr 进度 / 批量逐项事件）、`--json-out <文件>`（UTF-8 无 BOM 缩进报告）；错误、进度、结果统一带 `type` 字段；`probe` / `models list` / `presets list` / `doctor` 也支持 `--json`。
- 输出自动校验（`crates/engine/src/verify.rs`，`--verify full|basic|off`，默认 `full`）：写出成功后核对分辨率、帧率、时长、音轨存在与音画同步，并用 `ffmpeg -xerror -progress pipe:1 -f null -` 全量解码核对帧数；失败返回 `EngineError::Verify`（`code: verify_failed`），由输出守卫删除半成品、原素材不动。校验报告 `VerificationReport` 写入 `RunSummary.verification`、CLI JSON 与批量状态；桌面端同样默认 `full`。
- `probe.rs` 新增 `MediaDetail` / `probe_detail`：读取视频流时长、音频流时长（stream duration → MKV tags.DURATION → 容器时长），供校验判断音画同步。

### Changed
- 补帧帧率统一：推荐规则（`recommend.rs`）对 1 < 帧率 < 59.5 的源统一给出 `target_fps = Some(60)`，理由“现在每秒 X 帧，补到每秒 60 帧后动作更顺滑”；CLI `--target-fps`（1–240）按输出时间网格真实补帧（24 / 25 / 30 → 60），不写时保留默认 2× 模式；`--dry-run` 的尺寸、帧率、帧数与理由和实际输出一致（按实际输出帧率覆盖理由，不补帧时去掉该理由）。
- 便携版路径识别统一（`crates/core/src/paths.rs`）：新增 `resolve_models_dir` / `resolve_runtime_dll` / `resolve_worker` / `locate_tool`，顺序为环境变量 → exe 同目录（`models/`、`onnxruntime.dll`、`dxvideo-worker.exe`、`ffmpeg/`）→ 设置文件 → 数据目录 / 常见路径 / PATH；CLI 与桌面端共用，修复直接运行绿色版 CLI 时模型默认去 AppData、显示 0 个已安装的问题。
- 精简 FFmpeg 重新编译（`scripts/build-ffmpeg.sh`）：启用 `wrapped_avframe` 与 `pcm_s16le` 编码器（null 复用器的全量解码校验需要，`-f null -` 不再报“Default encoder for format null is probably disabled”），配置检查同步这两项；`scripts/test-ffmpeg-min.py` 新增各样本的全量解码校验与截断文件拦截用例（共 140 项）。
- 桌面端 `Ctx::resolve` 改用 core 统一路径解析；`PipelineJob` 新字段补默认值。

### Tests
- 单测 80 通过 / 1 ignored（core 27、engine 32、cli 4、inference 15+1 ignored、worker 2；新增 `validates_output_size_rules`、`portable_sidecar_wins_over_settings`、`detail_reports_stream_durations`、CLI 的 JSON 转义 / 尺寸解析 / 清单解析 / 批量状态往返等）；`cargo fmt` 与 `cargo clippy --workspace --all-targets -- -D warnings` 通过。
- 精简 FFmpeg 格式回归 140 项通过（新增各样本 `-f null -` 全量解码校验与截断文件拦截）；桌面 e2e 157 项通过（开发布局 + 绿色版 BUNDLED，均用精简 FFmpeg）；实测 24→60 补帧、`--out-size 1920x1080`、竖屏 `--out-height 1080`（608×1080）、批量跳过 / 重试 / `--force` / 破坏输出拦截、校验失败删半成品且原素材 sha256 不变、PowerShell 5.1 解析中文 JSON、绿色版目录内 `doctor` / `models list` / `run` 自动识别同目录资源。

## [0.8.5] - 2026-12-30（启动不再闪黑框 · 720p 4× 默认 4K · 补帧改为补到 60 帧）

### Fixed
- 打开软件时不再闪一下黑色控制台窗口：编码器探测（`crates/engine/src/encoder.rs` 的 `encoder_works`，启动时 `bootstrap` 调用）与「复制诊断信息」里的 `ffmpeg -version` 子进程补上 `CREATE_NO_WINDOW`（与解码/编码/推理子进程一致）。

### Changed
- 输出倍率：4× 模型直出超过 4096、但 3× 不超时，新增「3× 超采样（4K）」档（720p → 3840×2160）；720p 用 4× 模型默认就是 4K（原为 2× 2560×1440）。降采样从整数倍扩展为任意比例 Lanczos3（`downscale_rgb_to`），单帧预览与整段处理一致；`out_scale` 校验改为不超过模型实际输出倍率（4× 模型可用 4 / 3 / 2 / 1）。
- 补帧：下拉只保留「不补帧 / 补到 60 帧（RIFE 4.26）」。引擎按输出时间网格补帧（`InterpModelConfig.target_fps`）：保留源帧、空隙按时间比例调 RIFE 插帧（24→60 这类非整数倍也支持），输出固定 60fps 并与音轨时长对齐；源已是 60 帧或更高时保持原帧率不插帧。CLI / 旧预设的 2× 行为保留（`target_fps: None` 时仍按 `fps_multiplier`）。
- README、打包说明与 docs（DESIGN / PRD / DEV）同步补帧与 4K 输出说明。

### Tests
- 单测 71 通过 / 1 ignored（新增任意比例降采样、3× 输出倍率、目标帧率校验）；e2e 更新为 157 项断言（补帧 16→60 帧、720p 4× 默认 3× 超采样 4K 3840×2160），开发布局与绿色版 BUNDLED 均通过。

## [0.8.4] - 2026-12-30（去掉窗口右键菜单 · 更多设置再精简 · 去掉重复的“不上传”文案）

### Changed
- 窗口内禁用 WebView2 默认右键菜单（返回 / 刷新 / 另存为 / 打印 / 更多工具）：Rust 启动时把 `AreDefaultContextMenusEnabled` 设为 `false`，`tauri.conf.json` 关闭 `browserAcceleratorKeys`（刷新 / 打印等浏览器快捷键），前端再加 `contextmenu` 兜底拦截。
- 「更多设置」精简：去掉顶部灰色提示条；去掉独立的「硬件加速」信息块，改为「关于」里的一行“加速”（推理 / 编码的实际结果）；模型与组件许可收进可展开的「模型与组件许可」（默认折叠，内容不变）；底部说明缩为一行。
- 去掉与“本地处理”重复的“不会上传 / 不上传”文案（应用顶栏、空状态说明、关于、README、打包说明）。
- README 说明页同步：截图仍是 4 个模型的真实处理界面（顶栏文案已更新）。

### Tests
- e2e 更新为 156 项断言（新增“右键菜单已禁用”“设置面板精简：无顶部提示条、模型许可默认折叠”，去掉旧提示条断言）；开发布局与绿色版 BUNDLED 均通过。

## [0.8.3] - 2026-12-30（方案栏精简：显式模型 / 倍率 / 补帧 · 去掉三卡片、自动与预设）

### Changed
- 右侧方案栏移除「处理方式」三张卡片与「预设」下拉 / 另存为 / 删除：改为「放大模型」「输出倍率」「补帧」三项显式选择——放大模型选「不放大」或具体模型，补帧选「不补帧」或 RIFE，组合自然得到只放大 / 只补帧 / 一起做；两个都选「无」时禁用开始并提示。前端仍派生 `card` 传给后端，引擎与 CLI 不变。
- 去掉全部「自动」选项：打开视频时按后端推荐规则（分辨率 / 码率 / 帧率）直接预选具体模型并显示，预选提示悬停可看依据；`RecommendationView` 增加 `needsClarity` / `needsSmoothness` / `suggestedUpscaleModel` / `suggestedInterpModel` 字段。目前没有画面内容（动漫 / 实拍）识别，预选为 `nomosuni-2x` + `rife-4.26`（或仅补帧 / 仅放大）。
- 输出倍率去掉「自动」：列出模型直出与超采样档（1× / 2× / 4×），默认模型直出；直出超过 4096 时自动退到不超限的最高倍率（720p + 4× → 2× 超采样），超限选项置灰并标注；切换模型时按规则重算默认。
- 放大模型下拉文案精简为「场景 · 特点 · 倍率（模型短名）」：实拍 · 快速 2×（NomosUni）、实拍 · 精修 4×（较慢，RealPLKSR）、动漫 / 3D · 4×（Real-ESRGAN）、动漫 · 锐利 2×（AnimeJaNai V3），去掉「（非商用）」字样；补帧为「不补帧 / 流畅补帧（RIFE 4.26）」。
- 更多设置 → 关于：新增代码许可与模型许可清单（AnimeJaNai V3 的 CC BY-NC-SA 4.0 仅限非商业使用）；作者与 GitHub 占位填入（Pigbigstar / `github.com/pigbigstar/DxVideo`）。
- 发布准备：README 增加「下载」「系统要求」与 Releases / Issues 入口；仓库公开于 `https://github.com/pigbigstar/DxVideo`。
- 顺带修复：开始整段处理时清除被取消的单帧增强忙碌状态；「最近处理」清空后不再被先前发出的刷新请求覆盖。
- README / docs/DESIGN / docs/PRD / docs/DEV / packaging/README.txt 同步新界面与文案。

### Tests
- e2e 重写并扩充为 155 项断言（开发布局与绿色版 BUNDLED 均通过）：无自动选项、默认预选具体模型、下拉文案无非商用、输出倍率默认直出与 720p + 4× 降档并置灰、1× 超采样、不放大只补帧、两个都不选禁用、关于许可、无预设入口；单测 70 通过 / 1 ignored。

## [0.8.2] - 2026-12-29（界面精简：去掉输出质量/处理速度/模型路径 · 最近处理可清空 · 关于信息）

### Changed
- “更多设置”去掉「输出质量」「处理速度」：前者只改导出 H.264 的 CRF（22/18/15），不影响超分画质与单帧无损对比；后者只改编码器速度档（superfast / veryfast / medium），而总耗时主要由 AI 推理决定，收益很小，名字却容易让人以为会影响放大效果或处理速度。桌面端导出固定为 **CRF 18 + 自动编码档**；CLI 仍保留 `--crf` / `--encoder-preset` 供进阶使用，后端 `Settings` 字段与旧预设保持兼容读取。
- “更多设置”去掉「模型文件」路径与「打开」按钮：绿色版模型随包放在 exe 旁的 `models/`，普通用户无需定位；模型缺失提示改为“请重新解压完整的绿色版”，诊断信息仍包含脱敏后的模型目录，方便反馈问题。
- “更多设置”底部新增「关于」：版本号、作者 ID（占位待补充）、GitHub 地址（占位待补充），并保留「复制诊断信息」。
- 「最近处理」保留并新增「清空」按钮（二次确认）：清空列表与 `tasks.json` 中已结束的记录（完成 / 失败 / 取消），不删除已生成的视频；输出文件已不存在的记录不再显示。

### Tests
- core 新增 `clear_finished` 单测；e2e 更新设置面板断言并新增「关于占位」「清空最近处理（不删视频）」用例；开发布局与绿色版 BUNDLED 均通过。

## [0.8.1] - 2026-12-29（修复多块/多帧画面重复 · 更正性能数据）

### Fixed
- **修复预览与成片花屏/重复**：0.8.0 启用的 DirectML 图捕获（`ep.dml.enable_graph_capture=1` + `IoBinding`）在绑定 CPU 推理的内存输入/输出时不会按每次推理刷新——同一帧的后续分块、以及后续帧都会复用首次捕获的输入/输出，表现为画面被首块内容平铺/重复（竖屏、多分块、720p 以上视频必现，预览与整段成片都受影响）。DirectML 图捕获要求输入/输出都放在设备显存并手动拷贝；按该方式改通后实测对内置 5 个模型并无加速（与普通 DML 会话耗时相同），因此**移除图捕获**，超分/补帧恢复标准 DirectML 会话（逐块/逐帧独立推理，结果正确）。
- 更正 0.8.0 文档中的性能数字：去掉「快 10 倍 / 1.9s / 23ms」等由错误输出（复用首块结果）得出的数据。

### 真实实测（RTX 3080，720p30 `clip720.mp4` 60 帧，端到端 CLI 报告耗时；对比 v0.7.0）
- 动漫 4×→2×（animevideov3 + 2× ds2 变体）：19.7s → **8.5s（约 2.3 倍）**；输出 2560×1440 内容正确；
- 实拍 2×（nomosuni）：约 12s → **9.6s**；
- 补帧 30→60 帧（RIFE）：4.7s → **2.9s**；
- 一起做（动漫 4×→2× + 补帧）：约 17.7s；
- 单帧引擎 512 输入块：nomosuni 约 22ms、animevideov3 4× / 2× 变体 19–21ms、animejanai 约 16ms、RealPLKSR 约 0.39s（720p 单帧约 2–3s，和 v0.7 的「2–4s/帧」一致）；
- 体积不变：zip 47.7MB（95.9→47.7MB，-50.3%）。

### Tests
- 单测 69 通过 / 1 ignored；`cargo fmt --check`、`cargo clippy --workspace --all-targets -D warnings` 零告警；`scripts/test-ffmpeg-min.py` 123/123；e2e 151/151（开发布局 + 绿色版 BUNDLED）；
- 人工核验：竖屏 720×1280 与 720p 多分块输出逐像素色条边界检查、连续帧内容不同、补帧插值帧不同。

## [0.8.0] - 2026-12-29（体积减半：fp16 权重 + 8 位直出 + 2× 变体 + 自建精简 FFmpeg）

### Changed
- **绿色版 / 安装包体积减半**：zip **91.5MiB → 45.5MiB（95.9MB → 47.7MB，-50.3%）**，目录 156MB → 78MiB：
  - 模型全部重导出为「权重 fp16 存储 + fp32 计算 + 尾部 uint8 NHWC 融合输出」：RealPLKSR 29.9→15.16MB、RIFE 22.8→11.48MB、animevideov3 2.49→1.25MB（+2× 降采样变体 1.26MB）、animejanai 1.22MB、nomosuni 0.84MB；模型合计 57.2→31.2MB；精度与 fp32 基线相差约 PSNR 58.9–60.1dB（肉眼无差）；
  - 4× 模型（animevideov3）额外提供 **输出 2× 的降采样变体**（模型尾部融合 Lanczos3 2× 下采样），720p 超采样到 1440p 不再先出 4× 再在 CPU 缩小；
  - **不再随包分发 DirectML.dll（9.3MB zip）**：Windows 10 1903+ 系统自带 `C://Windows//System32//DirectML.dll`，ONNX Runtime 自动回退使用（本机验证系统 1.15.6 比原随包 1.15.4 更新）；绿色版只带 `onnxruntime.dll` 与 `onnxruntime_providers_shared.dll`；
  - FFmpeg：`ffmpeg.exe` 改用 `--enable-small -Os` 重编（27.9→17.3MB）；`ffprobe.exe` 改为**极简探测版**（只编入 demuxer/parser + flv/h263/msmpeg4/rv* 少量解码器，5.2MB，ffprobe 探测结果与完整版字段一致，仅缺 `pix_fmt` 等可选字段）；两个 exe 合计 56→22.5MB；`scripts/build-ffmpeg.sh` 同步固化配置；
  - 桌面 exe 体积优化（`opt-level="z"` + fat LTO + panic=abort + strip）：8.2→3.3MB。
- **管线**：解码读线程 + 帧缓冲池、编码写线程与推理并行；worker 模型初始化与解码/编码进程启动、编码器探测并行；worker 退出跳过 DirectML 会话析构（原先每次结束等约 3.5 秒）。
- `models/catalog.json`：5 个模型全部改为新文件名 / 新 sha256 / 新 size_bytes；`ModelSpec.variants` 支持按输出倍率选择模型变体（`animevideov3-4x` 带 `"2"` 变体），`UpscaleModelConfig.variant_downscale` 传给引擎；CLI / 桌面端在 `out_scale` 能整除模型倍率时自动选变体（缺变体文件时自动回退规范文件 + CPU 降采样）。
- 推理层输出的 u8 NHWC 直接 memcpy 贴块，不再做每帧 f32→u8 转换；兼容旧 fp32 模型（`OutMode::F32Chw`），`nomosuni-2x` 不再附带 2× 变体（`--out-scale 1` 走 CPU 降采样回退）。
- 0.8.0 曾尝试 DirectML 图捕获以提速，但实测对内置模型无加速且会产生错误的复用输出，已在 [0.8.1] 中移除。

### Tests
- 单测 69 通过 / 1 ignored；fmt/clippy 零告警；`scripts/test-ffmpeg-min.py` 123/123；e2e 151/151（开发布局 + 绿色版 `DXVIDEO_E2E_BUNDLED=1`，无 DirectML.dll）。

## [0.7.0] - 2026-12-29（模型重选：实拍精修 RealPLKSR · 动漫与 3D animevideov3 · 2D 动漫 AnimeJaNai）

### Changed
- **内置模型 6 → 5**（实测与选型见 `docs/MODELS.md` §3；用户主看 3D CG / 动漫，同时兼顾实拍与「只要效果好」）：
  - `nomosuni-2x`（保留，改名「实拍快速 2× 放大」，CC BY 4.0，0.8MB，720p→1440p 约 0.2s/帧）—— 日常批量与预览；
  - `realplksr-webphoto-4x`（新增，`4xNomosWebPhoto_RealPLKSR`，fp32 29.9MB，CC BY 4.0，`tile_pad=48`，720p 约 2–4s/帧）—— 实拍精修：皮肤/睫毛/发丝/胶片颗粒最真实（PSNR 不占优但观感最好）；
  - `animevideov3-4x`（新增，`Real-ESRGAN realesr-animevideov3`，2.5MB，BSD-3，固定 `1×3×512×512` 输入，720p→4× 约 0.37s/帧）—— 动漫与 3D CG 主力：4× 实测 3D 30.16/0.9028、2D 27.72/0.8832 均第一，超采样到 2× 与专用 2× 持平；
  - `animejanai-v3-sharp-2x`（加回，1.2MB，**CC BY-NC-SA 4.0 非商用**，720p→1440p 约 0.25s/帧）—— 纯 2D 动漫 2× 精修：34.21/0.9494，高于 4× 超采样 2.6dB；
  - `rife-4.26`（不变，MIT，22.8MB）。
  - 移除 `span-4x-nomos8k`、`modernspanimation-2x`、`esrgan-x4plus-anime`、`deh264`（同时取消「1× 只修不放大」档；4× 模型仍可选 1× / 2× 超采样输出）。
- **推荐与文案**：`--content anime` → `animevideov3-4x`；`--content live` / 自动仍 `nomosuni-2x`；界面下拉标签更新为「实拍快速 2× / 实拍精修 4×（较慢）/ 动漫与 3D 4× / 动漫锐利 2×（非商用）」，非商用许可在 NOTICE / MODELS / 界面标注。
- 因项目在 GitHub **免费开源分发**，CC BY-NC-SA 4.0 的 `animejanai-v3-sharp-2x` 合规可用（仅限非商业；商业化需移除该模型，其余 4 个均可商用）。
- 绿色版：zip 85.1 → 91.5MB（目录 150 → 156MB，模型合计约 57MB）。

### Tests
- 单测 64 通过 / 1 ignored；`cargo fmt --check` 与 `cargo clippy --workspace --all-targets -D warnings` 零告警。
- e2e 151/151：开发布局与绿色版（`DXVIDEO_E2E_BUNDLED=1`）均全过（模型列表 4 个 + 自动、4 个放大模型逐帧跑通、720p 4× 超采样、4:3 画幅 640×480）。

## [0.6.0] - 2026-12-29（单帧放大预览 · 精简内置 FFmpeg）

### Added
- **单帧放大预览**（解决「160×90 → 320×180 看不清区别」）：
  - **滚轮缩放 + 拖动平移**：1×–8×，滚轮以光标为锚（鼠标下的画面点不动）；放大后按住拖动平移；工具条 `适应 | 1:1 | − | 百分比 | +`，双击舞台在「适应 ↔ 1:1」切换，键盘 `+` / `-` / `0`，Esc 复位
  - **放大镜**（工具条开关）：跟随光标的 216×156 浮窗，左半原片、右半处理后，同时显示光标处的同一局部；与主舞台分界线联动；放大镜开启时滚轮切换放大镜倍率 2×/3×/4×，不动主舞台
  - **大图模式**（工具条开关）：隐藏右侧方案栏，舞台铺满窗口，Esc 退出
  - 放大后分界线仍按屏幕比例切分、两侧严格对齐同一视野（缩放平移作用在视口内的两层图像，裁剪在外层视口）
- **精简内置 FFmpeg**：`scripts/build-ffmpeg.sh` 自建（FFmpeg 8.1 + libx264 + libaom + NVENC/QSV/AMF 头 + libvpl + zlib，全部固定版本与 sha256）；只保留 DxVideo 用到的能力：全部内置解码器/demuxer、AV1 软解（libaom-av1）、libx264 / h264_nvenc / h264_qsv / h264_amf、aac / png / mjpeg / rawvideo、mp4/mov/rawvideo/image2/pipe/null、file/pipe/fd 协议、少量必要滤镜；去掉其余外部编码库、网络、字幕、蓝光、SDL/Vulkan/OpenCL、硬件解码器（拆帧在 CPU 做）与 ffplay。内置的两个 exe 由 322MB 降到约 56MB
- **`scripts/test-ffmpeg-min.py`**：精简 FFmpeg 格式回归（13 种容器/编码 × ffprobe / 抽帧 / 无损 PNG / MJPEG / 转码 / 音频 copy + 编码器自检 + 解码器清单，共 123 项断言）

### Changed
- 单帧舞台结构：两层视口（`.frame-layer-after` / `.frame-layer-before`）+ 内层 `.frame-zoom`，共用 `--k/--tx/--ty`；分界线拖动热区（±10px，或抓到手柄/分界线本身）优先于平移；切视图 / 换文件 / 退出大图模式时复位缩放与放大镜
- 旧版「1:1 时容器滚动」改为统一缩放模型：`1:1` = 一个输出像素对一个屏幕像素（`k = 输出像素宽 / 舞台宽`）并居中
- `scripts/package.sh` 默认打包 `vendor/ffmpeg/bin` 的精简版（`DXVIDEO_PACKAGE_FFMPEG` 仍可指向完整版覆盖）；绿色版 zip 由 187.1MB 降到约 待填MB（目录 待填MB）
- e2e 新增放大预览断言段（F2：缩放锚点、平移不改分界线、分界线拖动不改缩放、键盘 ±0、1:1/适应、放大镜开关与倍率、大图模式与 Esc），共 153 项；测试输入视频仍由完整版 FFmpeg 生成（精简版没有 testsrc2/sine 滤镜），被测应用可用 `FFMPEG` / `FFPROBE` 指向精简版

### Fixed
- 放大查看单帧细节时不再需要靠系统放大镜；超采样、4:3 等原有对比能力不受影响
- 精简 FFmpeg 中 `-i -`（编码器 stdin 输入）需要 `fd` 协议（FFmpeg 8 把 `-` 映射到 `fd:`），已编入并纳入回归

## [0.5.0] - 2026-12-29（一页工作台 · 选帧对比 · 原片不再加滤镜）

### Added
- **一页工作台**：除「更多设置」外全部收进同一页——顶栏文件条 + 左侧舞台与时间轴 + 右侧方案栏（处理方式 / 放大模型 / 输出倍率 / 补帧方案 / 预设 / 输出摘要 / 开始处理整段）。同一页内切换三种视图：帧对比（`frame`）→ 处理中（`proc`，进度、剩余时间、暂停/继续/取消、画面预览）→ 整段结果对比（`result`，沿用整段播放器）
- **拖动时间轴选帧 + 单帧自动高清化**：时间轴按帧步进（`‹ ›` 逐帧、可拖动），拖动时先用低清速览，松手后用当前方案处理这一帧并与原片滑块对比（默认 50%）；换模型 / 输出倍率 / 处理方式后**自动重算当前帧**；「补帧」没有单帧意义，只显示原片并附一句说明
- **无损原片与真实原片**：
  - 后端新增 `enhance_frame` 命令（`time` → `frame_index`，`ffmpeg` 抽 RGB24 → 常驻预览 worker 推理 → 可选 `downscale_rgb` 超采样 → 写 PNG 到 `%LOCALAPPDATA%\DxVideo\preview\frame_<seq>_{before,after}.png`，经资源协议本地读取）；同帧缓存复用解码结果，换模型只重建 worker；整段处理开始前释放预览 worker 显存
  - 移除逐帧对比路径上的所有 CSS 滤镜（`.compare-before` / `.compare-before-wrap` 的 `filter: blur(1.5px) saturate(.78) contrast(.9) brightness(.96)`）
  - 舞台宽高比跟随视频真实画幅（`--ar`），不再写死 16:9 + `object-fit: cover` 裁切；新增「适应 / 1:1」缩放查看（1:1 = 处理后 1 输出像素对 1 屏幕像素，原片按同一倍率对齐视野）
- **`compare_images` 改为无损 PNG + 按帧对齐**：`in_fps` / `out_fps` 对齐同一时刻，返回两个 PNG 路径（`preview/cmp_<seq>_{before,after}.png`），不再返回 960 宽 JPEG base64
- e2e 重写并扩充（覆盖：工作台四态、单帧原片无滤镜/原始分辨率/真实画幅、拖时间轴选帧、换模型与输出倍率自动重算、1:1 缩放、5 个放大模型逐帧跑通、整段补帧/放大/一起做、720p 4× 自动超采样与 4× 直出拦截、4:3 画幅单帧与结果、最近处理）

### Changed
- 界面由「空状态 / 已载入 / 处理中 / 完成 / 预览完成」五屏改为「空状态 + 工作台」两屏；最近处理移到空状态；预设保存/删除、方案栏仍留在工作台右侧
- 单帧对比滑块与整段对比滑块共用 `--pos` 与键盘操作（←/→ 每次 4%，Shift 10%，Home/End 到两端）
- 结果视图保留整段对比播放器（播放/暂停、时间轴、逐帧、空格、无法解码时逐帧抽图回退）、「打开所在文件夹」「返回预览」；「返回预览」回到同一页的帧视图并可继续调方案
- 预设 / 方案变更后在结果视图里先记 `dirty`，返回预览时再重算当前帧
- `start_run` 只做整段处理：移除 `preview / start_secs / duration_secs` 参数与预览分支，任务一律写入任务记录
- 追加 `downscale_rgb` 为公开导出，供预览管线复用超采样缩小

### Removed
- **移除「先看 2 秒效果」整条链路**：界面按钮、预览完成页、后端 `StartRequest.preview/start_secs/duration_secs` 与 `start_run` 预览分支、`preview/preview.mp4` 产物（选帧单帧对比取代它）
- 移除旧「已载入 / 处理中 / 完成」屏的交互与「再做一次 / 换个方案」按钮（改由同一页切换与右侧方案栏承担）

## [0.4.0] - 2026-12-29（超采样 4×→2× · 模型精简为 6 个全开源可商用）

### Added
- **4× 超采样到 2×（先放大 4× 再缩小 2×）**：
  - 引擎 `PipelineJob.out_scale`：最终输出相对输入的倍率（4× 模型可设 2 / 1，须整除模型倍率）；新增 `crates/engine/src/downscale.rs`，放大后在送编码器前用 Lanczos3（可分离、按行并行）缩小；「一起做」时仍在原分辨率补帧、放大后缩小
  - 输出最长边上限 4096（RTX 30 系 H.264 NVENC 上限）：超限时开始前返回中文提示“输出尺寸 5120×2880 超过硬件编码上限…”，不再让 ffmpeg 报英文错
  - 界面：4× 模型时出现「输出倍率」：自动（放得下 4× 直出，放不下自动 2× 超采样）/ 4× 直出 / 2× 超采样；实时显示如 `输出 2560×1440 · 4× 超采样到 2×（画面更干净）`，强制 4× 直出超限时禁用开始并提示；卡片结果与底部摘要同步显示超采样
  - 命令行：`dxvideo-cli run --out-scale <N>`
  - 解决 720p 视频 + 4× 模型（5120×2880）必报错的问题：720p 自动输出 2560×1440
- 模型清单改为 6 个全部可再分发/商用的模型：新增 `nomosuni-2x`（2x-NomosUni_span_multijpg，Helaman，CC BY 4.0，SPAN 2×，16.1ms/512 tile）、`modernspanimation-2x`（2x-ModernSpanimationV1，TNTwise，MIT，SPAN 2×，20.3ms/512 tile）；RIFE 4.26 改由官方 `hzwer/Practical-RIFE` 源重新导出（逐字节一致，哈希不变）

### Changed
- 移除 5 个模型：`realesrgan-x4plus`（RRDB 写实 4×，378.3ms/块，比 SPAN 慢约 16 倍）、`openproteus-2x`（许可未声明）、`animejanai-v3-sharp-2x`（CC BY-NC-SA 非商用）、`drunet`（130MB 纯降噪）、`rife-4.22-lite`（26.8ms vs 29.0ms，几乎无差）；内置模型从 9 个减到 6 个（5 个超分/修复 + 1 个补帧），绿色版 zip 约从 350MB 降到 195MB
- 默认/自动模型改为 `nomosuni-2x`（实拍）与 `modernspanimation-2x`（动漫）；`span-4x-nomos8k` 主角色改为「实拍精修 4×」；内置预设同步；`esrgan-x4plus-anime` 标注较慢，保留作动漫插画 4×
- `NOTICE`、`README`、`packaging/README.txt`、`docs/MODELS.md` 同步新模型清单、来源哈希、许可与超采样说明

### Fixed
- 720p 用 4× 模型处理时输出 5120×2880 超出 H.264 硬件编码上限导致失败：现在自动超采样到 2× 输出 2560×1440；仍超限时给出中文提示

## [0.3.0] - 2026-12-29（改名 DxVideo · 整段对比 · 先看 2 秒 · 内置 FFmpeg）

### Changed
- 软件更名为 **DxVideo**：桌面程序 `DxVideo.exe`、工作区包 `dxvideo-core / dxvideo-inference / dxvideo-worker / dxvideo-engine / dxvideo-cli`（worker 二进制 `dxvideo-worker.exe`）、绿色版 `dist/DxVideo-<版本>-win-x64/`；Tauri `productName: DxVideo`、`identifier: com.dxvideo.desktop`、窗口标题与界面文案同步
  - 数据目录改为 `%LOCALAPPDATA%\DxVideo`；首次启动自动从旧 `%LOCALAPPDATA%\10VE` 复制 `settings.json / presets.json / tasks.json`（不覆盖新目录已有文件、不删旧目录，旧目录里的 models / runtime 不动）
  - 环境变量改名 `DXVIDEO_*`（`DXVIDEO_DATA_DIR / DXVIDEO_MODELS_DIR / DXVIDEO_ORT_DLL / DXVIDEO_WORKER / DXVIDEO_FFMPEG / DXVIDEO_FFPROBE / DXVIDEO_OPEN_FILE / DXVIDEO_PACKAGE_*`），同时通过 `paths::env_compat` 兼容读取旧 `10VE_*`；e2e 环境变量改为 `DXVIDEO_E2E_*`
  - 界面主题存储键改为 `dxvideo-theme`（读取时回退旧 `10ve-theme`）
- 模型下拉框在中文名后附原模型名（如 `实拍通用 4× 放大（Real-ESRGAN x4plus）`）：`catalog.json` 新增 `orig_name`、`ModelSpec.orig_name`、`ModelView.origName`；9 个模型全部补齐

### Added
- **完成页整段视频对比**：两个静音 `<video>` 同步播放原片与结果，按时间对齐；控制条支持 播放/暂停、时间轴拖到任意位置、上一帧/下一帧（按输出帧率）、空格键播放/暂停；保留拖动分界线左右对比。很短的片段（<10 秒）时间码显示到 0.1 秒。WebView2 无法直接解码时自动回退为逐帧抽图
  - 资源访问按文件放行：新增 `assetProtocol`（scope 为空）+ `allow_file`，仅放行当前输入/输出与最近处理涉及的文件，不放开整个磁盘
  - 最近处理：点整条记录即打开原片与结果的整段对比（“上次处理的结果”），条目内独立“打开”按钮，新增“返回”
- **转换前先看 2 秒效果**：已载入页新增「先看 2 秒效果」按钮，用当前方案真实处理后输出到 `%LOCALAPPDATA%\DxVideo\preview\preview.mp4`；完成页显示“预览效果”+ 对比播放器 + “满意，处理整段视频 / 返回调整”；预览不写任务记录与最近处理
  - 引擎 `PipelineJob` 新增 `trim_start / trim_duration`：解码输入与音频输入加 `-ss / -t`，计划帧数按裁剪时长估算；`start_run` 新增 `preview / start_secs / duration_secs`（时长默认 2 秒、限制 0.5–10 秒），返回 `preview`
- **内置 FFmpeg**：绿色版自带 `ffmpeg/ffmpeg.exe`、`ffmpeg/ffprobe.exe`（BtbN FFmpeg-Builds `ffmpeg-n8.1-latest-win64-gpl-8.1.zip`，实测 `ffmpeg version n8.1.4-54-gc9f829d653-20261228`，GPLv3）与 `ffmpeg/COPYING.GPLv3.txt`
  - 工具查找顺序：环境变量 → 设置 → exe 同目录 → exe 同目录下的 `ffmpeg/` → `%ProgramFiles%\FFmpeg` 等常见位置 → PATH；用户无需再安装 FFmpeg
  - `scripts/package.sh` 打包内置 FFmpeg（可用 `DXVIDEO_PACKAGE_FFMPEG` 覆盖来源）；`NOTICE`、`packaging/README.txt` 补齐 GPLv3 声明、哈希与源码地址

### Fixed
- 桌面端启用 Tauri `protocol-asset` 并按文件放行，修复本地视频无法在界面对比播放的问题
- e2e 适配 v0.3 并扩充：整段对比播放器（就绪/时间码/拖动时间轴/逐帧/播放/暂停/分界线）、最近处理点开对比与返回、2 秒预览全流程（预览文案/文件/时长/不写任务记录/满意后整段处理并写任务记录）；绿色版模式不设 FFmpeg 环境变量、验证自动使用包内 `ffmpeg/`

## [0.2.0] - 2026-12-29（P2 界面 / 桌面应用 / P3 打磨 / P4 打包）

### Added
- **Tauri 2 桌面应用** `apps/desktop/`（`DxVideo.exe`）：接真实引擎跑通 空 → 已载入 → 处理中 → 完成 四态
  - 界面来自原型（`ui/index.html` + `app.css` + `app.js`，纯静态、无 npm 构建），通过 `window.__TAURI__` 直接调命令
  - 命令：`bootstrap`（设置/预设/模型状态/最近处理/编码器探测）、`pick_video`、`pick_folder`、`probe_video`（含首帧缩略图与推荐）、`compare_images`、`start_run`、`pause_run`、`resume_run`、`cancel_run`、`update_settings`、`save_preset`、`delete_preset`、`recent`、`open_in_folder`、`open_path`
  - 事件：`run-progress` / `run-done` / `run-error` / `run-cancelled`；支持拖放视频、命令行/“打开方式”直接载入视频
  - 自动定位 ffmpeg/ffprobe（环境变量 → 设置 → exe 同目录 → `%ProgramFiles%\FFmpeg` → PATH）
  - 真实桌面端到端自测 `apps/desktop/tests/e2e.mjs`（驱动真实 exe + WebView2 远程调试）：补帧与高清放大各跑一遍、产物用 ffprobe 核对，27 项断言通过
- **硬件加速默认走显卡**：
  - 推理一直走 DirectML（显卡）；**视频编码默认 `auto`**：依次探测 `h264_nvenc` → `h264_qsv` → `h264_amf`，都不可用才回退 `libx264`（本机 3080 实测 NVENC 端到端成功）
  - `dxvideo-engine::encoder`：探测（320×240 3 帧试编）、别名归一化、x264 preset → NVENC `p1..p7` / QSV / AMF 质量映射、中文显示名（`encoder_display_zh`）
  - `PipelineJob.video_encoder`（默认 `auto`）、`RunSummary.video_encoder`；CLI 新增 `--encoder <auto|nvenc|qsv|amf|x264>`；`doctor` 显示实际编码器；界面“更多设置 → 硬件加速”显示推理与编码的实际结果，完成页标注“显卡加速”
- **导出固定为 MP4**：输出容器 mp4 / `.mp4` 扩展名，H.264 + yuv420p + faststart；音频不兼容时转 AAC
- P2.0 静态界面稿 `prototype/`（`index.html` + `prototype.css` + `prototype.js` + 2 张演示图）：空 / 已载入 / 处理中 / 完成四态、更多设置 Sheet、浅色与深色主题、对比滑块与预设交互
- 按用户验收反馈重做已载入页：处理方式直说“高清放大 / 补帧 / 一起做”，同屏可选放大模型、补帧方案与预设（选择 / 另存为 / 重名提示 / 删除），卡片与面板实时显示输出尺寸、帧率与预计时间；“更多设置”收为输出质量、处理速度、保存位置；阶段文案与完成页标签同步更新
- 原型无头浏览器交互自测扩到 95 项全通过 + 补帧完整流程跑通（**待用户复核验收**）
- 同步修订 `docs/DESIGN.md`、`docs/PRD.md`（功能直白表述 + 模型/预设入口）

- **P3 打磨（第一批）**：
  - 处理中画面预览：按当前进度时间从原视频抽帧（`preview_frame` 走 ffmpeg 管道输出 JPEG，不落临时文件），约每秒刷新一次
  - “最近处理”显示输出视频的真实缩略图（取 0.5s 帧，取不到则用首帧，文件已删则回退占位图标）
  - 更多设置新增“模型文件”：显示模型文件夹路径（可一键打开）与“复制诊断信息”（脱敏：用户目录替换为 `<用户目录>`，含版本、系统、编码器、ffmpeg 版本、模型就绪状态）
  - `compare_images` / `probe_video` / `preview_frame` / 缩略图改为 ffmpeg 管道直出，不再写 `cache/` 临时文件；这些命令改为异步执行，不再阻塞窗口事件循环
  - 缺少模型文件时：放大/补帧选项旁直接提示“缺少 xx 模型文件”，“开始”按钮禁用并给出指引
- 工程卫生：`cargo fmt --all`、`cargo clippy --workspace --all-targets` 与 `apps/desktop` 的 clippy 全部零告警

### Changed
- 阶段文案与完成页标签随“显卡加速”更新：完成页副标题追加“· 显卡加速”；`Stage::Finalizing` → “正在保存…”
- `docs/DEV.md` 增补桌面应用构建/运行/自测、路径解析顺序与编码器说明

- **模型补齐（两批共新增 6 个，9/9 全部 verified）**：
  - `span-4x-nomos8k`（实拍快速 4×，SPAN，ONNX fp16 0.9MB，512 tile 23.6ms / 43.9 tiles/s，PyTorch 对照 PSNR 59.8dB，CC BY 4.0）
  - `deh264`（去压缩块 1×，RealPLKSR，ONNX fp16 15.1MB，512 tile 155ms，PSNR 54.2dB，CC BY 4.0）
  - `rife-4.22-lite`（速度优先补帧，ONNX 19.6MB，1280×768 26.8ms/帧，PSNR 101.37dB，MIT）
  - 新增导出/对照脚本 `scripts/poc/export_spandrel_onnx.py`、`check_spandrel_parity.py`；`export_rife_onnx.py` 支持 `--scales`（4.22-lite 为 8/4/2/1）
  - 推荐规则：“真人 / 实拍”优先 `realesrgan-x4plus`，回退 `span-4x-nomos8k`
  - 第二批：`openproteus-2x`（实拍高画质 2×，Compact，ONNX fp16 1.2MB，512 tile 14.9ms / 67 tiles/s，PSNR 63.2dB）、`animejanai-v3-sharp-2x`（动漫锐利 2×，Compact，ONNX fp16 1.2MB，512 tile 14.9ms，PSNR 66.95dB，CC BY-NC-SA 4.0）、`drunet`（通用降噪 1×，ONNX fp32 130.6MB，512 tile 43.3ms，PSNR 95.95dB，固定噪声 15/255；fp16 转换失败保留 fp32）
  - `export_spandrel_onnx.py` 修正 fp16 转换（对 spandrel 描述符调用 `half()`）；单测：catalog 就绪 9 个、Upscale verified 7 个；`preset` 的待验证校验测试改为临时把 `drunet` 标为 pending
- **P4 绿色版**：`scripts/package.sh` 生成 `dist/DxVideo-0.2.0-win-x64/`（274MB）+ zip（225.5MB）：`DxVideo.exe`、`dxvideo-worker.exe`、`dxvideo-cli.exe`、`WebView2Loader.dll`、`onnxruntime.dll` + `DirectML.dll`、9 个已验证模型、`README.txt`、`NOTICE.txt`
  - 绿色版验证：`DXVIDEO_E2E_BUNDLED=1` 模式 e2e 43/43（空数据目录，从 exe 同目录自动找到模型/运行库/worker；9 个模型逐个跑通）
  - `apps/desktop/tests/e2e.mjs` 增加 `DXVIDEO_E2E_BUNDLED` 模式；新增 `apps/desktop/tests/` 与 `packaging/README.txt`；e2e 扩展为 43 项：模型列表断言（放大 7 + 自动、补帧 2 + 自动）+ 6 个新增模型逐个在界面选模型跑通并核对输出尺寸 + “一起做”完整流程（产物 640×360 · 32fps · 16 帧）；开发布局与绿色版均 43/43 通过
- **P5 开源准备**：`LICENSE`（MIT，ADR-0004）、`NOTICE`（模型与第三方组件许可）、重写 `README.md`（含 4 张真实界面截图）、`docs/p2/P2-report.md`（Tauri/编码器/绿色版实测与踩坑记录）
- `.gitignore`：忽略 `apps/desktop/gen/`、`dist/`

### Fixed
- 遗留的 TS/JS 细节：`#hwInfo` 文案两行、最近处理缩略图占位回退、缺模型时禁用开始
- `resolution_text` 去掉无意义的分支；`build_progress` 标注 `allow(too_many_arguments)` 等 clippy 清理

### 计划
- 发布前复核 OpenProteus 许可与 AnimeJaNai 非商用条款；为 9 个模型补公开下载地址
- 发布前复核 RIFE 4.26 权重来源；上传 GitHub / Release（待用户给仓库地址）

## [0.1.0] - 2026-12-29（P1 核心）

### Added
- Rust 工作区：`crates/core`、`crates/inference`、`crates/worker`、`crates/engine`、`crates/cli`
- `models/catalog.json`：9 个精选模型的唯一数据源；已验证 3 个（`realesrgan-x4plus`、`esrgan-x4plus-anime`、`rife-4.26`）
- `dxvideo-core`：模型目录、三张卡片内置预设 + 用户预设存储、推荐规则（分辨率/帧率/码率/内容提示）、设置、任务历史
- `dxvideo-inference`：ORT/DirectML 会话、分块超分（OOM 时 tile 减半并重建会话）、RIFE 插帧（64 对齐、边缘复制填充）、sha256 校验、本地导入、curl 下载 + 原子落盘
- `dxvideo-worker`：`dxvideo-worker` 独立进程与 `[u32 头长][u32 负载长][JSON][二进制帧]` 协议；单帧超时/崩溃自动重启并重试（上限 2 次）
- `dxvideo-engine`：ffprobe JSON 解析（含旋转校正、封面图排除）、解码 → [RIFE + 切镜守卫] → [分块超分] → libx264 编码管线、音频直通（不兼容编码转 AAC）、奇数尺寸 pad、进度/ETA、暂停/继续、取消清理半成品
- `dxvideo-cli`（`dxvideo-cli`）：`probe / run / presets list / models list|import|fetch / doctor`；`--dry-run`、`--json`、`--json-progress`；Ctrl+C 优雅取消
- 补帧最后一帧复制，使 2 倍帧率输出时长与音轨严格一致（90 帧 → 180 帧，而非 P0 的 179）
- 实拍模型 Real-ESRGAN x4plus 导出 ONNX fp16（36.3MB，PSNR 120dB 对照；512 tile 378.3ms）
- `scripts/build.sh`、`scripts/test.sh`；`docs/p1/P1-report.md` 验收报告；`rust-toolchain.toml` 固定 GNU 工具链

### Verified（实测）
- 完整 3 秒 720p30 测试片「两个都要」：90 → 180 帧，5120×2880@60fps，3.000s / 7.34MB，2 分 39 秒
- 480×270 45 帧 + AAC → 1920×1080 45 帧，AAC 原样保留（1.5s 对齐）
- 切镜：`cut_2s.mp4` 检测并跳过 1 处跨镜头插帧
- 取消：退出码 130，无半成品、无残留进程；暂停/继续：输出完整，耗时增加≈暂停时长
- worker 崩溃：任务中强杀 `dxvideo-worker.exe`，自动重启 1 次并成功完成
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
