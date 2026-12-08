"""Compares the GPU output of fg-bench with the numpy mirror on recorded frames.

python -m fgref.gpu_match DUMP_DIR PREVIOUS_FRAME CURRENT_FRAME GPU_OUTPUT.rgba
"""

import glob
import sys

import numpy as np

from fgref.mvgen import dilate_by_depth, interpolate

WIDTH, HEIGHT = 1280, 800


def decode_b10g11r11(raw: np.ndarray) -> np.ndarray:
    packed = raw.view(np.uint32).reshape(HEIGHT, WIDTH)

    def channel(bits, mantissa, exponent):
        fraction = (bits & ((1 << mantissa) - 1)).astype(np.float32)
        biased = ((bits >> mantissa) & ((1 << exponent) - 1)).astype(np.int32)
        return np.where(biased == 0, fraction / (1 << mantissa) * 2.0 ** -14,
                        (1 + fraction / (1 << mantissa)) * 2.0 ** (biased - 15))

    return np.stack([channel(packed & 0x7FF, 6, 5), channel((packed >> 11) & 0x7FF, 6, 5),
                     channel((packed >> 22) & 0x3FF, 5, 5)], axis=-1).astype(np.float32)


def load(directory: str, frame: str):
    def raw(pattern):
        return np.fromfile(glob.glob(f"{directory}/dump-{frame}-{pattern}.raw")[0], dtype=np.uint8)

    hudless = decode_b10g11r11(raw("img11523_*"))
    velocity = raw("img11393_*").view(np.float16).reshape(HEIGHT, WIDTH, 2).astype(np.float32)
    presented = raw("swapchain").reshape(HEIGHT, WIDTH, 4)[..., [2, 1, 0]].astype(np.float32) / 255
    return hudless, velocity, presented


def depth(directory: str, frame: str) -> np.ndarray:
    path = glob.glob(f"{directory}/dump-{frame}-img71_*.raw")[0]
    return np.fromfile(path, dtype=np.float32).reshape(HEIGHT, WIDTH)


def main() -> None:
    directory, first, second, gpu_path = sys.argv[1:5]
    previous, _, _ = load(directory, first)
    current, velocity, presented = load(directory, second)
    depth_current = depth(directory, second)
    flow = dilate_by_depth(velocity, depth_current, 2)
    expected = interpolate(previous, current, presented, flow, depth_previous=depth(directory, first),
                           depth_current=depth_current)
    gpu = np.fromfile(gpu_path, dtype=np.uint8).reshape(HEIGHT, WIDTH, 4)[..., :3].astype(np.float32) / 255
    difference = np.abs(gpu - expected)
    print(f"max abs difference {difference.max() * 255:.1f}/255, mean {difference.mean() * 255:.4f}/255")
    print(f"pixels differing by more than 2/255: {100 * (difference.max(axis=-1) > 2 / 255).mean():.3f}%")
    mse = np.mean((gpu - expected) ** 2)
    print(f"PSNR of GPU against the numpy mirror: {10 * np.log10(1 / max(mse, 1e-12)):.2f} dB")


if __name__ == "__main__":
    main()
