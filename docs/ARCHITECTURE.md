# 架构 · ARCHITECTURE

> 状态：已定稿（2026-12-29）｜ 相关 ADR：0001、0002、0003

## 1. 总览

三层结构，没有 Python：

```
界面层   Tauri 2 外壳 + WebView2（HTML/CSS/TS）      仅负责画界面、发命令、收事件
   │  Tauri command / event（JSON）
核心层   Rust（crates/core + engine + inference）   队列、预设、推荐、管线、调度
   │  std::process + 管道 / 动态库调用
引擎层   ffmpeg.exe 子进程   onnxruntime.dll（DirectML）    models/*.onnx
```

- **单一进程视角**：UI 与核心同进程（Rust 主进程内 tokio 运行时）；推理在**独立 worker 进程**（crates/worker），OOM 或驱动异常只杀 worker。
- **无状态前端**：界面所有状态来自核心层事件；刷新/重开不丢任务（任务状态落盘 `tasks.json`）。

## 2. 目录

```
10VideoEnhancer/
├─ apps/desktop/         Tauri 2 应用（src-tauri/ + 前端 ui/）
├─ crates/
│  ├─ core/              领域模型：Preset、Task、MediaInfo、Settings、推荐规则
│  ├─ engine/            管线：ffmpeg 探测/解码/编码、分帧调度、进度事件、取消
│  ├─ inference/         ORT 会话、tiling、fp16、模型下载与校验
│  └─ worker/            推理 worker 可执行（stdin/stdout 或本地 socket 协议）
├─ models/catalog.json   模型清单与元数据（进 git）
├─ models/               .onnx 权重（不进 git，按需下载）
├─ docs/
└─ scripts/              构建、模型导出、POC 脚本
```

数据目录（运行时）：`%LOCALAPPDATA%\DxVideo\`（首次启动从旧 `%LOCALAPPDATA%\10VE\` 迁移 settings/presets/tasks）
- `models/` 权重缓存；`presets.json` 用户预设；`settings.json`；`tasks.json`；`logs/`；`thumbs/`

## 3. 视频处理管线

```
输入文件
  → probe（ffprobe：分辨率/帧率/时长/编码/音轨）
  → 解码：ffmpeg -i in -f rawvideo -pix_fmt rgb24 pipe:1
  → 分帧：读固定字节数 = W*H*3 → 帧序号
  → (可选) 补帧 worker：RIFE ONNX，输出倍帧
  → (可选) 超分 worker：ESRGAN/SPAN ONNX，tile 推理
  → 编码：rawvideo pipe → ffmpeg（libx264, crf, yuv420p, +faststart）
        音轨/字幕：-map 0:a? -c:a copy（可选转码兜底）
  → 输出：<原名>_enhanced.mp4（重名自动加序号）
```

关键点：
- **帧序即真相**：进度 = 已处理帧 / 预计输出帧；补帧后帧数翻倍需在 probe 时计算。
- **背压**：解码 → 处理 → 编码三级管道用有界通道，编码慢时阻塞读帧，内存恒定（约 10~20 帧）。
- **取消/暂停**：取消 = 杀子进程 + 清管道；暂停 = 停止向 worker 发帧并让 ffmpeg 阻塞。
- **场景切换**：补帧前用 ffmpeg `scdet` 或帧差检测，切镜处不插帧，避免鬼影。
- **色彩**：保持输入色彩空间；非 sRGB 走 ffmpeg 转换到 yuv420p bt709 兜底（v1 不做 HDR 专项）。
- **内存**：整条管线不持有全片帧，只保留环形缓冲 + 最新预览帧（JPEG，推给界面）。

## 4. 推理 worker

- ORT 1.2x + DirectML EP（`DML`），fp16 优先，失败回退 fp32。
- tile 大小与 overlap 写在 catalog（如 256/16），按显存自适应降档（检测 OOM 时 tile 减半重试一次）。
- worker 协议：长度前缀 JSON（控制）+ 共享内存/管道（帧 RGB 数据）。v1 用管道即可。
- 超时：单帧超过 N 秒视为卡死，重启 worker（最多 2 次）。

## 5. 前端（Tauri）

- 技术：Tauri 2 + Vite + TypeScript + Svelte（轻、无虚拟 DOM 负担）——最终以 P2 启动时选型为准，写进 ADR。
- 设计系统在 `ui/src/design/`：tokens（CSS 变量）+ 基础组件（Button、Card、Progress、SliderCompare、Sheet）。
- 状态：一个 store，通过 Tauri event 订阅核心层进度（节流到 10Hz）。
- 窗口：无边框圆角（Win11 drop shadow + Mica）；最小 880×620，默认 1080×720。

## 6. 错误处理

| 失败 | 表现 | 恢复 |
|---|---|---|
| 模型未下载 | 卡片显示“首次使用需下载 ~xx MB” | 自动下载 + 进度 + 重试 |
| 显存不足 | “这个视频太大，已自动降低精度重试” | worker 降档重试 1 次，仍失败给“用更快模式” |
| 视频损坏/不支持 | 拖入时即提示“这个文件打不开” | 不进入处理流程 |
| 磁盘满 | 处理前检查输出盘剩余空间（预估 ≥ 3× 输出） | 提示更换目录 |
| worker 崩溃 | 任务标红，界面仍可用 | “重试”按钮 |

一切错误文案写到 `docs/DESIGN.md` 的文案表里审过再用；面向用户的错误必须是一句人话 + 一个动作。

## 7. 暂缓/演进方向（不在 v1）

- CUDA / TensorRT 加速包（可选组件下载）
- 批量队列、更多输出格式、HDR、字幕烧录、macOS/Linux 移植
