"""Deterministic stand-in for `fg-bench`: parses the same argv and writes a seeded RGBA8 image to `--output`.

It does not generate frames from the inputs; it only checks that they exist and seeds the image from `--t`, the
previous-frame file name and `--layer`.
"""

import argparse
import sys
import zlib
from pathlib import Path

import numpy as np

HEIGHT = 800
WIDTH = 1280
TILE = 8
NOISE_LEVELS = 6
INPUT_FLAGS = ("previous", "current", "velocity", "presented", "depth_previous", "depth_current")


def build_parser() -> argparse.ArgumentParser:
    """Accepts exactly the flags the tools pass to fg-bench."""
    parser = argparse.ArgumentParser()
    parser.add_argument("--previous", required=True)
    parser.add_argument("--current", required=True)
    parser.add_argument("--velocity", required=True)
    parser.add_argument("--presented", required=True)
    parser.add_argument("--depth-previous", required=True)
    parser.add_argument("--depth-current", required=True)
    parser.add_argument("--output", required=True)
    parser.add_argument("--t", required=True, type=float)
    parser.add_argument("--iterations", required=True, type=int)
    parser.add_argument("--layer", type=int, default=0)
    return parser


def render(previous: str, t: float, layer: int) -> np.ndarray:
    """HxWx4 uint8 image, a pure function of its arguments."""
    seed = zlib.crc32(f"{t!r}|{Path(previous).name}|{layer}".encode())
    rng = np.random.default_rng(seed)
    coarse = rng.integers(0, 256, size=(HEIGHT // TILE, WIDTH // TILE, 4), dtype=np.uint8)
    image = np.repeat(np.repeat(coarse, TILE, axis=0), TILE, axis=1)
    noise = rng.integers(0, NOISE_LEVELS, size=image.shape, dtype=np.uint8)
    image = (image // 2 + noise).astype(np.uint8)
    image[..., 3] = 255
    return image


def main() -> int:
    """Writes the image; returns 1 when an input file is missing."""
    arguments = build_parser().parse_args()
    for flag in INPUT_FLAGS:
        if not Path(getattr(arguments, flag)).is_file():
            sys.stderr.write(f"missing input --{flag.replace('_', '-')}\n")
            return 1
    render(arguments.previous, arguments.t, arguments.layer).tofile(arguments.output)
    return 0


if __name__ == "__main__":
    sys.exit(main())
