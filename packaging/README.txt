DxVideo · 本地视频高清放大 / 补帧（绿色版 v0.3.0）
====================================================

【第一次使用，只需两步】
1. 解压整个文件夹（不要只拷 exe，models/ 与 ffmpeg/ 要和 DxVideo.exe 在一起）。
2. 双击 DxVideo.exe。
   本包已内置 FFmpeg（ffmpeg\ffmpeg.exe、ffmpeg\ffprobe.exe），**不需要另外安装**。

【怎么用】
- 把视频拖进窗口（或点“点击选择”，或把视频拖到 DxVideo.exe 图标上）。
- 选「高清放大」「补帧」「一起做」之一；下面可选放大模型、补帧方案和预设。
- 想先确认效果：点「先看 2 秒效果」→ 看对比 → 满意点「满意，处理整段视频」，不满意点「返回调整」。
- 点「开始」处理整段视频。完成后：
  · 左右拖动画面上的分界线查看“原片 / 处理后”；
  · 用下面的播放键、时间轴、‹ › 逐帧查看任意一帧（空格键也能播放/暂停）；
  · “最近处理”里的条目可以直接点开，再次查看整段对比。

【默认就是最快、最省心的设置】
- 推理固定走显卡（DirectML，不需要安装 NVIDIA 的 CUDA/cuDNN）。
- 视频编码默认优先显卡（NVIDIA NVENC → Intel QSV → AMD AMF），都不支持才用 CPU。
  实际生效的编码器在“更多设置（右下角齿轮）→ 硬件加速”里能看到。
- 导出格式固定为 MP4（H.264 + AAC/原音频），与原视频放在一起：
  文件名加 _clear（高清放大）/ _smooth（补帧）/ _enhanced（一起做），不会覆盖原视频。
- “更多设置”里还有：输出质量（标准 / 高 / 极高）、处理速度（自动 / 更快 / 更好）、
  保存位置、外观（浅色 / 深色）、模型文件夹、复制诊断信息。

【已知情况】
- 内置全部 9 个已验证模型（下拉框里中文名后面括号显示原模型名）：
  实拍 4× 放大（Real-ESRGAN x4plus）、动漫 4× 放大（Real-ESRGAN x4plus anime 6B）、
  实拍高画质 2×（2x-OpenProteus Compact）、实拍快速 4×（4x-Nomos8k SPAN）、
  动漫锐利 2×（2x-AnimeJaNai V3 Sharp）、去压缩块（1x-DeH264 RealPLKSR）、
  通用降噪（DRUNet (DPIR)）、质量优先补帧（RIFE 4.26）、速度优先补帧（RIFE 4.22-lite）。
- 需要系统有 WebView2 运行时（Windows 11 自带；缺的话安装 “Microsoft Edge WebView2 Runtime”）。
- 所有处理都在本机完成，不上传任何数据。
- 命令行版：dxvideo-cli.exe --help（适合批处理/脚本）。
- 从旧版（10VE）升级：首次启动会自动复制旧设置、预设与最近处理记录到
  %LOCALAPPDATA%\DxVideo，不会动旧目录里的文件。

【许可】
- 本软件代码：MIT License（见 NOTICE.txt）。
- 内置 FFmpeg：GPLv3 构建（BtbN FFmpeg-Builds，版本 n8.1.4），独立可执行文件，
  许可全文见 ffmpeg\COPYING.GPLv3.txt；源码获取：https://github.com/BtbN/FFmpeg-Builds
  或 https://ffmpeg.org/download.html 。
- 模型权重的作者与许可见 NOTICE.txt。
