# Changelog

格式参考 Keep a Changelog；版本号遵循语义化版本。

## [Unreleased]

### Added
- 立项文档：PRD、架构、设计规范、模型清单、路线图、开发流程
- 三条架构决策记录（ADR-0001 ~ 0003）
- P0 超分链路打通：`spikes/ort-poc` 用 ort + DirectML 跑通 Real-ESRGAN anime ONNX
- 导出与对照脚本：`scripts/poc/export_esrgan_onnx.py`、`scripts/poc/check_esrgan_parity.py`
- `docs/poc/P0-report.md` 记录环境结论与实测数据
- P0 门禁通过：ESRGAN fp16 512 tile 119.6ms（上游 ncnn 188.1ms）；RIFE 4.26 ONNX 动态导出，1280×768 29.0ms/帧，PSNR 100.28dB
- `spikes/ort-poc/src/bin/rife.rs`：RIFE DirectML 插帧与测速
- `spikes/ort-poc/src/bin/pipe.rs`：最小端到端管线（ffmpeg 解码 → RIFE+切镜守卫 → 512 重叠分块超分 → libx264 编码），90 帧 720p → 179 帧 5K@60fps
- 脚本：`export_rife_onnx.py`、`check_rife_parity.py`、`pad_ppm.py`、`convert_fp16.py`、`bench_dml_esrgan.py`、`bench_ncnn_esrgan.py`
- 根因记录：RIFE 4.26 需要 64 对齐输入；原版 `warplayer` 无法动态导出，已在 `scripts/poc/rife_warp.py` 重写

### 备注
- 仍无用户可用功能；下一步 P1（core / engine / inference / worker crate）
