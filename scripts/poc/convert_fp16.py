"""Convert an fp32 ONNX model to fp16 (IO stays fp32) for DirectML EP testing.

Usage: convert_fp16.py <in.onnx> <out.onnx>
"""
import sys

import onnx
from onnxconverter_common import float16

src, dst = sys.argv[1], sys.argv[2]
m = onnx.load(src, load_external_data=True)
m16 = float16.convert_float_to_float16(m, keep_io_types=True)
onnx.save_model(m16, dst, save_as_external_data=False)
print("saved", dst)
