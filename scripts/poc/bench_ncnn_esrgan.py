"""Baseline speed: upstream ncnn-vulkan path for realesrgan-x4plus-anime on a 512x512 tile.

Reproduces the settings used by upstream `backend/src/ncnn/UpscaleNCNN.py`
(UpscaleWithNCNNMode): vulkan compute, fp16 storage/packed, on-GPU allocators.

Usage: bench_ncnn_esrgan.py <model_prefix> <in.ppm> <out.ppm> [runs]
  model_prefix: path without .param/.bin (e.g. .../models/realesrgan-x4plus-anime/realesrgan-x4plus-anime)
"""
import sys
import time

import numpy as np
import ncnn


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
    prefix, in_ppm, out_ppm = sys.argv[1:4]
    runs = int(sys.argv[4]) if len(sys.argv) > 4 else 10
    img = np.ascontiguousarray(read_ppm(in_ppm))
    h, w, _ = img.shape

    net = ncnn.Net()
    net.opt.use_vulkan_compute = True
    net.opt.use_fp16_packed = True
    net.opt.use_fp16_storage = True
    net.opt.use_fp16_arithmetic = False
    net.opt.use_int8_storage = True
    net.opt.use_int8_arithmetic = False
    net.set_vulkan_device(0)
    blob = ncnn.VkBlobAllocator(net.vulkan_device())
    staging = ncnn.VkStagingAllocator(net.vulkan_device())
    net.opt.blob_vkallocator = blob
    net.opt.staging_vkallocator = staging
    net.opt.workspace_vkallocator = blob
    assert net.load_param(prefix + ".param") == 0
    assert net.load_model(prefix + ".bin") == 0

    def once():
        ex = net.create_extractor()
        mat = ncnn.Mat.from_pixels(img, ncnn.Mat.PixelType.PIXEL_RGB, w, h)
        mat.substract_mean_normalize([], [1 / 255.0, 1 / 255.0, 1 / 255.0])
        ex.input("data", mat)
        ret, out = ex.extract("output")
        assert ret == 0
        arr = np.array(out)
        return (arr.transpose(1, 2, 0) * 255.0).clip(0, 255).astype(np.uint8)

    t = time.perf_counter()
    res = once()
    warm = time.perf_counter() - t
    print(f"warmup {warm*1000:.1f}ms out={res.shape}")

    ts = []
    for _ in range(runs):
        t = time.perf_counter()
        res = once()
        ts.append(time.perf_counter() - t)
    avg = sum(ts) / len(ts)
    print(
        f"ncnn-vulkan {w}x{h} -> {res.shape[1]}x{res.shape[0]}: "
        f"avg={avg*1000:.1f}ms best={min(ts)*1000:.1f}ms => {1.0/min(ts):.2f} tiles/s"
    )
    write_ppm(out_ppm, res)


if __name__ == "__main__":
    main()
