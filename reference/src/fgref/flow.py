"""Block-matching optical flow on a luma pyramid (the same idea as FidelityFX optical flow)."""

from dataclasses import dataclass

import cv2
import numpy as np
from numpy.typing import NDArray


@dataclass(frozen=True, slots=True, kw_only=True)
class FlowOptions:
    block: int = 8
    levels: int = 4
    radius: int = 4
    refine_radius: int = 2
    smoothness: float = 0.005
    subpixel_steps: tuple[float, ...] = (0.5, 0.25)


def luma(image: np.ndarray) -> np.ndarray:
    return (image[..., 0] * 0.299 + image[..., 1] * 0.587 + image[..., 2] * 0.114).astype(np.float32)


def _refine(
    reference: np.ndarray, target: np.ndarray, prior: NDArray[np.int32], block: int, radius: int, smoothness: float
) -> NDArray[np.int32]:
    height, width = reference.shape
    blocks_y, blocks_x = height // block, width // block
    ys, xs = np.mgrid[0:height, 0:width]
    prior_x = np.repeat(np.repeat(prior[..., 0], block, axis=0), block, axis=1)
    prior_y = np.repeat(np.repeat(prior[..., 1], block, axis=0), block, axis=1)

    best_cost = np.full((blocks_y, blocks_x), np.inf, dtype=np.float32)
    best = np.zeros((blocks_y, blocks_x, 2), dtype=np.int32)
    for delta_y in range(-radius, radius + 1):
        for delta_x in range(-radius, radius + 1):
            sample_x = np.clip(xs + prior_x + delta_x, 0, width - 1)
            sample_y = np.clip(ys + prior_y + delta_y, 0, height - 1)
            difference = np.abs(reference - target[sample_y, sample_x])
            block_difference = difference.reshape(blocks_y, block, blocks_x, block).sum(axis=(1, 3))
            cost = block_difference + smoothness * block * block * (abs(delta_x) + abs(delta_y))
            better = cost < best_cost
            best_cost = np.where(better, cost, best_cost)
            best[better] = (delta_x, delta_y)
    return prior + best


def _subpixel(
    reference: np.ndarray, target: np.ndarray, flow: NDArray[np.float32], block: int, steps: tuple[float, ...]
) -> NDArray[np.float32]:
    height, width = reference.shape
    blocks_y, blocks_x = height // block, width // block
    xs, ys = np.meshgrid(np.arange(width, dtype=np.float32), np.arange(height, dtype=np.float32))
    base_x = np.repeat(np.repeat(flow[..., 0], block, axis=0), block, axis=1)
    base_y = np.repeat(np.repeat(flow[..., 1], block, axis=0), block, axis=1)
    for step in steps:
        best_cost = np.full((blocks_y, blocks_x), np.inf, dtype=np.float32)
        best = np.zeros((blocks_y, blocks_x, 2), dtype=np.float32)
        for delta_y in (-step, 0.0, step):
            for delta_x in (-step, 0.0, step):
                sampled = cv2.remap(
                    target,
                    xs + base_x + delta_x,
                    ys + base_y + delta_y,
                    interpolation=cv2.INTER_LINEAR,
                    borderMode=cv2.BORDER_REPLICATE,
                )
                block_difference = (
                    np.abs(reference - sampled).reshape(blocks_y, block, blocks_x, block).sum(axis=(1, 3))
                )
                better = block_difference < best_cost
                best_cost = np.where(better, block_difference, best_cost)
                best[better] = (delta_x, delta_y)
        flow = flow + best
        base_x = np.repeat(np.repeat(flow[..., 0], block, axis=0), block, axis=1)
        base_y = np.repeat(np.repeat(flow[..., 1], block, axis=0), block, axis=1)
    return flow


def estimate_flow(previous: np.ndarray, current: np.ndarray, *, options: FlowOptions | None = None) -> np.ndarray:
    """Flow from `previous` to `current`, one vector per pixel (constant inside each block)."""
    options = options or FlowOptions()
    block, levels, radius = options.block, options.levels, options.radius
    refine_radius, smoothness, subpixel_steps = options.refine_radius, options.smoothness, options.subpixel_steps
    height, width = previous.shape[:2]
    multiple = block << (levels - 1)
    pad_y = (-height) % multiple
    pad_x = (-width) % multiple
    pyramids = []
    for image in (previous, current):
        gray = np.pad(luma(image), ((0, pad_y), (0, pad_x)), mode="edge")
        pyramid = [gray]
        for _ in range(levels - 1):
            pyramid.append(cv2.resize(pyramid[-1], None, fx=0.5, fy=0.5, interpolation=cv2.INTER_AREA))
        pyramids.append(pyramid)

    flow: NDArray[np.int32] | None = None
    final: NDArray[np.int32] | NDArray[np.float32] | None = None
    for level in range(levels - 1, -1, -1):
        reference, target = pyramids[0][level], pyramids[1][level]
        if flow is None:
            prior = np.zeros((reference.shape[0] // block, reference.shape[1] // block, 2), dtype=np.int32)
            search = radius
        else:
            prior = np.repeat(np.repeat(flow, 2, axis=0), 2, axis=1) * 2
            search = refine_radius
        flow = _refine(reference, target, prior, block, search, smoothness)
        if level == 0 and subpixel_steps:
            final = _subpixel(reference, target, flow.astype(np.float32), block, subpixel_steps)
        else:
            final = flow

    if final is None:
        message = "levels must be at least 1"
        raise ValueError(message)
    dense = np.repeat(np.repeat(final, block, axis=0), block, axis=1).astype(np.float32)
    return dense[:height, :width]


def estimate_flow_dis(previous: np.ndarray, current: np.ndarray) -> np.ndarray:
    """Dense inverse-search flow (Kroeger et al., 2016), medium preset."""
    estimator = cv2.DISOpticalFlow.create(cv2.DISOPTICAL_FLOW_PRESET_MEDIUM)
    previous_gray = (luma(previous) * 255).astype(np.uint8)
    current_gray = (luma(current) * 255).astype(np.uint8)
    # The OpenCV stub requires a flow array; None makes OpenCV allocate it, and zeros give a different result.
    return estimator.calc(previous_gray, current_gray, None)  # ty: ignore[no-matching-overload]
