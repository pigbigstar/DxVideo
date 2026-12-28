"""Pad a P6 PPM to a target size using edge replication (RIFE needs multiples of 64).

Usage: pad_ppm.py <in.ppm> <out.ppm> <W> <H>
"""
import sys
import numpy as np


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
        f.write(img.tobytes())


def main():
    src, dst, w, h = sys.argv[1], sys.argv[2], int(sys.argv[3]), int(sys.argv[4])
    img = read_ppm(src)
    ih, iw, _ = img.shape
    assert w >= iw and h >= ih, (w, h, iw, ih)
    pad = np.pad(img, ((0, h - ih), (0, w - iw), (0, 0)), mode="edge")
    write_ppm(dst, pad)
    print(f"{src} {iw}x{ih} -> {dst} {w}x{h}")


if __name__ == "__main__":
    main()
