# ADR-0003 · 首版只支持 9 个策展模型，不做自定义导入

- 日期：2026-12-29
- 状态：已接受
- 决策人：项目总负责人（用户已确认：接受 9 个模型、不做导入）

## 背景

上游支持 50+ 模型与三套后端（PyTorch/TensorRT/NCNN）。Rust + ONNX 路线下，模型必须逐个导出并验证；
无节制扩充会让首版延期且质量不可控。用户要求 “精选 9 个，效果最好、适用性不同”。

## 决策

1. 首版固定 9 个模型：7 个超分/修复（Real-ESRGAN x4plus、x4plus-anime、OpenProteus 2x、Nomos8k-SPAN 4x、AnimeJaNai V3 Sharp 2x、DeH264 1x、DRUNet 1x）+ 2 个补帧（RIFE 4.26、RIFE 4.22-lite）。详见 `docs/MODELS.md`。
2. 不支持用户导入模型；模型清单进 `models/catalog.json`，权重按需下载并校验 sha256。
3. 单模型替换需满足：同角色、同或更优的实测质量/速度、ONNX 可导出、许可清晰，并更新本 ADR 的继任记录。

## 后果

- 正面：范围可控；每个模型都能单独调优与验证；UI 友好名可控。
- 负面：GMFSS/AnimeSR 等 PyTorch 专属模型不再提供；少数冷门场景效果可能不如上游。
- 缓解：若 P0 发现某模型无法导出，用同角色的“次优但可导”模型替换并在 `docs/poc/` 记录。
