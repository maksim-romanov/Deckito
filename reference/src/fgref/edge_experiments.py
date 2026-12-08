"""Variants of the motion field on the three-frame recordings: block mean, per-pixel game
velocity, depth-dilated per-pixel velocity. Compared on the whole frame and on motion edges."""

import sys

import cv2
import numpy as np

from fgref.mvgen import _sample, _smoothstep, chain_velocity, dilate_by_depth
from fgref.dumps import load_frame as load
from fgref.triplet_eval import psnr


def _luma(image: np.ndarray) -> np.ndarray:
    return image[..., 0] * 0.299 + image[..., 1] * 0.587 + image[..., 2] * 0.114


def block_mean(velocity: np.ndarray, block: int = 8) -> np.ndarray:
    height, width = velocity.shape[:2]
    mean = velocity.reshape(height // block, block, width // block, block, 2).mean(axis=(1, 3))
    return np.repeat(np.repeat(mean, block, axis=0), block, axis=1)


def render(previous, current, flow, t=0.5, fallback_low=0.03, fallback_high=0.12) -> np.ndarray:
    height, width = current.shape[:2]
    ys, xs = np.mgrid[0:height, 0:width].astype(np.float32)

    def lookup(x, y):
        return flow[np.clip(np.floor(y + 0.5).astype(int), 0, height - 1),
                    np.clip(np.floor(x + 0.5).astype(int), 0, width - 1)]

    first = lookup(xs, ys)
    moved = lookup(xs - (1 - t) * first[..., 0], ys - (1 - t) * first[..., 1])
    from_previous = _sample(previous, xs + t * moved[..., 0], ys + t * moved[..., 1])
    from_current = _sample(current, xs - (1 - t) * moved[..., 0], ys - (1 - t) * moved[..., 1])
    disagreement = np.abs(from_previous - from_current).max(axis=-1)
    fallback = _smoothstep(fallback_low, fallback_high, disagreement)[..., None]
    warped = from_previous * (1 - t) + from_current * t
    blended = previous * (1 - t) + current * t
    return warped * (1 - fallback) + blended * fallback


def motion_edges(velocity: np.ndarray) -> np.ndarray:
    gradient = np.abs(cv2.Sobel(velocity[..., 0], cv2.CV_32F, 1, 0)) + np.abs(cv2.Sobel(velocity[..., 1], cv2.CV_32F, 0, 1))
    wide = cv2.dilate((gradient > 2.0).astype(np.uint8), np.ones((9, 9), np.uint8))
    return wide.astype(bool)


def main() -> None:
    directory = sys.argv[1]
    for first in map(int, sys.argv[2:]):
        a, b, c = (load(directory, first + offset) for offset in range(3))
        hud = np.abs(b["presented"] - np.clip(b["color"], 0, 1)).max(axis=-1) > 0.05
        keep = ~hud
        edges = motion_edges(c["velocity"]) & keep
        chain = chain_velocity(c["velocity"], b["velocity"])
        variants = {
            "block mean (current)": block_mean(chain),
            "per pixel": chain,
            "per pixel, depth dilated 1": dilate_by_depth(chain, c["depth"], 1),
            "per pixel, depth dilated 2": dilate_by_depth(chain, c["depth"], 2),
        }
        print(f"frames {first}-{first + 2}: edge pixels {100 * edges.mean():.1f}%")
        for name, flow in variants.items():
            result = render(a["color"], c["color"], flow)
            print(f"  {name:28s} all {psnr(result, b['color'], keep):6.2f} dB   edges {psnr(result, b['color'], edges):6.2f} dB")


if __name__ == "__main__":
    main()


def residual_refine(previous, current, flow, radius=2, smoothness=0.005, block=8):
    """Adds one uniform correction per block on top of a per-pixel prior flow."""
    height, width = current.shape[:2]
    blocks_y, blocks_x = height // block, width // block
    ys, xs = np.mgrid[0:height, 0:width].astype(np.float32)
    current_luma = _luma(current)
    side = 2 * radius + 1
    costs = np.zeros((side * side, blocks_y, blocks_x), dtype=np.float32)
    for index in range(side * side):
        dx, dy = index % side - radius, index // side - radius
        sampled = _sample(previous, xs + flow[..., 0] + dx, ys + flow[..., 1] + dy)
        term = np.abs(current_luma - _luma(sampled))
        costs[index] = term.reshape(blocks_y, block, blocks_x, block).sum(axis=(1, 3)) + smoothness * block * block * (abs(dx) + abs(dy))
    best = np.argmin(costs, axis=0)
    shift = np.stack([(best % side - radius), (best // side - radius)], axis=-1).astype(np.float32)
    shift_full = np.repeat(np.repeat(shift, block, axis=0), block, axis=1)
    return flow + shift_full


def compare_refined() -> None:
    directory = sys.argv[1]
    for first in map(int, sys.argv[2:]):
        a, b, c = (load(directory, first + offset) for offset in range(3))
        keep = ~(np.abs(b["presented"] - np.clip(b["color"], 0, 1)).max(axis=-1) > 0.05)
        edges = motion_edges(c["velocity"]) & keep
        chain = chain_velocity(c["velocity"], b["velocity"])
        dilated = dilate_by_depth(chain, c["depth"], 2)
        rows = {
            "block mean + refine r2": residual_refine(a["color"], c["color"], block_mean(chain), 2),
            "block mean + refine r3": residual_refine(a["color"], c["color"], block_mean(chain), 3),
            "dilated2 + refine r1": residual_refine(a["color"], c["color"], dilated, 1),
            "dilated2 + refine r2": residual_refine(a["color"], c["color"], dilated, 2),
            "dilated2 + refine r3": residual_refine(a["color"], c["color"], dilated, 3),
        }
        print(f"frames {first}-{first + 2}")
        for name, flow in rows.items():
            result = render(a["color"], c["color"], flow)
            print(f"  {name:26s} all {psnr(result, b['color'], keep):6.2f} dB   edges {psnr(result, b['color'], edges):6.2f} dB")
