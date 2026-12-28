"""DirectML EP timing for the exported ESRGAN ONNX on a 512x512 tile.

Usage: bench_dml_esrgan.py <model.onnx> <in.ppm> <out.ppm> <device_id> [runs]
"""
import sys
import time

import numpy as np
import onnxruntime as ort


def read_ppm(path):
    data = open(path, "rb").read()
    parts = data.split(maxsplit=4)
    assert parts[0] == b"P6"
    w, h = int(parts[1]), int(parts[2])
    return np.frombuffer(parts[4], dtype=np.uint8).reshape(h, w, 3)


def write_ppm(path, img):
    h, w, _ = img.shape
    with open(path, "wb") as f:
        f.write(f"P6\n{w} {h}\n255\n".encode())
        f.write(np.ascontiguousarray(img).tobytes())


def main():
    model, in_ppm, out_ppm, dev = sys.argv[1], sys.argv[2], sys.argv[3], int(sys.argv[4])
    runs = int(sys.argv[5]) if len(sys.argv) > 5 else 10
    img = read_ppm(in_ppm)
    h, w, _ = img.shape
    x = (img.astype(np.float32) / 255.0).transpose(2, 0, 1)[None]
    so = ort.SessionOptions()
    so.graph_optimization_level = ort.GraphOptimizationLevel.ORT_ENABLE_ALL
    sess = ort.InferenceSession(
        model, sess_options=so, providers=[("DmlExecutionProvider", {"device_id": dev})]
    )
    print("providers", sess.get_providers(), "device_id", dev, "inputs", [(i.name, i.type, i.shape) for i in sess.get_inputs()])

    def once():
        return sess.run(None, {sess.get_inputs()[0].name: x})[0]

    t = time.perf_counter()
    out = once()
    print(f"warmup {(time.perf_counter()-t)*1000:.1f}ms out={out.shape}")
    ts = []
    for _ in range(runs):
        t = time.perf_counter()
        out = once()
        ts.append(time.perf_counter() - t)
    print(f"dml dev{dev} {w}x{h}: avg={sum(ts)/len(ts)*1000:.1f}ms best={min(ts)*1000:.1f}ms => {1.0/min(ts):.2f} tiles/s")
    y = (out[0].clip(0, 1).transpose(1, 2, 0) * 255.0 + 0.5).astype(np.uint8)
    write_ppm(out_ppm, y)


if __name__ == "__main__":
    main()
