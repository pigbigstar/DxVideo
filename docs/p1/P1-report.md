# P1 验收报告 · 核心链路

> 日期：2026-12-29 ｜ 结论：**P1 通过** ｜ 代码版本：见 `v0.1.0-p1` 标签
> 环境：Windows 11 + RTX 3080（10GB）｜ DirectML EP（device 0）｜ ffmpeg/ffprobe n7.1.1（PATH）｜ GNU 工具链

## 1. 交付物

| crate / 路径 | 职责 | 单测 |
|---|---|---|
| `crates/core`（dxvideo-core） | 模型目录、预设（3 内置 + 用户存储）、推荐规则、设置、任务历史 | 24 通过 |
| `crates/inference`（dxvideo-inference） | ORT/DirectML 会话、分块超分与 OOM 降档、RIFE 插帧与切镜检测、sha256 校验/导入/下载 | 11 通过（+1 手动：本地 HTTP 下载通过） |
| `crates/worker`（dxvideo-worker） | `dxvideo-worker` 独立进程 + 长度前缀帧协议 + 客户端（超时/崩溃重启） | 2 通过 |
| `crates/engine`（dxvideo-engine） | ffprobe 解析、解码→补帧→超分→编码管线、音频直通、进度、暂停/取消、错误归类 | 19 通过 |
| `crates/cli`（dxvideo-cli） | `dxvideo-cli`：`probe / run / presets / models / doctor` | — |
| `models/catalog.json` | 9 个精选模型目录；**已验证 3 个**（见 MODELS.md） | 由 core 校验 |

**工作区单测合计：56 通过、0 失败、1 忽略（手动下载测试另行通过）。** 回归命令：`bash scripts/test.sh`；构建：`bash scripts/build.sh`。

## 2. 真实端到端验收（本机 GPU）

| # | 场景 | 结果 |
|---|---|---|
| 1 | 更流畅（RIFE 4.26）：`sample_720p30.mp4` 前 6 帧 | 6 → **12 帧**，1280×720@60fps，2.1s（含首次加载） |
| 2 | 更清楚（动漫模型）+ 音频直通：480×270 / 1.5s / 45 帧 + AAC | → **1920×1080 / 45 帧**，音频 AAC 原样保留，音画时长均 1.5s，7.4s（6.1 输出帧/秒） |
| 3 | 切镜守卫：`cut_2s.mp4` 60 帧两次硬切 | 60 → **120 帧**@60fps，检测并跳过 **1 处**跨镜头插帧，3.4s |
| 4 | 两个都要（2 帧冒烟） | 2 → 4 帧，**5120×2880@60fps**，4.2s |
| 5 | **完整视频**：`sample_720p30.mp4` 90 帧，两个都要 | 90 → **180 帧**，5120×2880@60fps，3.000s，7.34MB，**2 分 39 秒**（1.1 输出帧/秒；P0 无 worker 为 158.2s/179 帧） |
| 6 | 实拍模型（Real-ESRGAN x4plus fp16）`--content live` 2 帧 | → 5120×2880，6.3s（含首次加载）；512 tile **378.3ms**（动漫模型 119.6ms） |
| 7 | 取消（1.8s 时触发） | 退出码 **130**，3s 内结束；“已取消，没有生成文件”；半成品已删除，无残留 ffmpeg/worker 进程 |
| 8 | 暂停/继续（0.8s 暂停、3.5s 继续） | 45 帧完整输出；耗时 9.8s（基线 7.4s，多出≈暂停时长）；暂停在帧边界生效 |
| 9 | 推理进程崩溃：任务中途强杀 `dxvideo-worker.exe` | 自动重启 **1/2 次**并重试当前帧；10 帧全部成功，输出可解码；日志有“恢复”提示，无残留进程 |
| 10 | 模型下载（curl + sha256 + 原子落盘） | 本地 HTTP 测试通过（手动 `--ignored` 测试），校验失败不会留下文件 |

复现（Git Bash，仓库根目录执行；`$C` 为开发资产目录）：

```bash
bash scripts/build.sh
C=docs/poc/cache; B=target/release/dxvideo-cli.exe
$B doctor --runtime "$C/ort-runtime/onnxruntime.dll" --models-dir "$C"
$B run "$C/sample_720p30.mp4" --card both --out "$C/out.mp4" \
   --models-dir "$C" --runtime "$C/ort-runtime/onnxruntime.dll"
# 取消/暂停/崩溃恢复自测：加 --qa-cancel-after-ms 1800 / --qa-pause-after-ms 800 --qa-resume-after-ms 3500，
# 或运行中 taskkill //F //IM dxvideo-worker.exe
```

## 3. 实现要点（与 ARCHITECTURE 的对应）

- **进程隔离**：`dxvideo-cli` 启动 `dxvideo-worker.exe` 子进程；协议为 `[u32 头长度][u32 负载长度][JSON 头][二进制帧]`（小端）。worker 崩溃/单帧超时（默认 180s，可 `--timeout`）→ 杀掉重启并重试当前帧，最多 2 次；超过上限任务失败，主程序不退出。
- **超分管线**：512 tile、重叠 16、边缘复制；显存不足时自动把 tile 减半（最低 128）并重建 DirectML 会话重试，最多 2 次。**说明：OOM 降档路径已实现并经编译/单测，未在真实爆显存下演练。**
- **补帧管线**：RIFE 在低分辨率帧上插值 → 超分每帧；切镜用低分辨率采样 MAD，命中后复制当前帧并复用已超分结果；最后一帧补一帧复制，使 2 倍帧率下时长与音轨严格一致（故 90→180 而非 P0 的 179）。
- **音频**：AAC/MP3/AC3/EAC3/ALAC 直接复制；其余编码（PCM/Opus 等）自动转 AAC 192k；无音轨或 `--audio none` 输出无音轨。
- **编码**：libx264 + yuv420p + `+faststart`；奇数输出尺寸自动 pad 1 像素满足 yuv420p；输出先写目标文件，失败/取消由守卫删除。
- **背压与内存**：顺序单线程流水线，靠管道阻塞自然背压；内存恒定在 2–3 帧 + 1 帧输出缓冲（5K 帧约 44MB/帧）。未引入 tokio。
- **模型选择**：`--content live` 且模型已验证时，内置卡片改用实拍模型（x4plus）；`auto/anime` 用动漫模型。用户预设不覆盖模型。
- **错误提示**：`EngineError::user_message_zh()` 输出面向用户的一句话（如“显卡内存不够用了……”），技术细节另起一行，只进日志/详情。

## 4. 尚未完成（不阻塞 P1 验收，进入后续阶段）

- 模型：已验证 **3 / 9**（`realesrgan-x4plus`、`esrgan-x4plus-anime`、`rife-4.26`）；其余 6 个（`openproteus-2x`、`span-4x-nomos8k`、`animejanai-v3-sharp-2x`、`deh264`、`drunet`、`rife-4.22-lite`）仍为 `pending`，UI 中灰显、不可选。计划在 P2 界面成型后、P4 打包前补齐并逐个回填哈希与基准。
- 模型下载地址：已验证模型尚无公开 URL，目前用 `models import` 手动导入；`download_url` 配好后 `models fetch` 即可用（下载与校验逻辑已测）。
- 处理中的“最新帧预览（JPEG）”：P1 未做，留到界面阶段（P2/P3）。
- 磁盘空间预检、字幕流：未做（P3/以后）。
- 推理单帧真实超时只通过代码路径与 worker 崩溃测试间接覆盖，未单独构造 180s 卡死。
- 打包所需 Tauri/GNU 可行性未在本阶段处理（P2 开工第一件事）。

## 5. 下一步

**P2 · 界面**：先出静态界面稿给用户验收“好不好看、好不好用”，通过后再接 Tauri 2 + 真实引擎。
