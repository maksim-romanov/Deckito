"""Numpy mirror of the GPU passes in crates/fg-gpu/shaders (dilate.comp, interpolate.comp).

Input frames are display-referred floats in [0, 1] (the HUD-less image), the velocity maps
current -> previous in pixels, and `presented` is the real current frame with HUD.
"""

import numpy as np
from scipy.ndimage import map_coordinates

def _sample(image: np.ndarray, x: np.ndarray, y: np.ndarray) -> np.ndarray:
    """Bilinear sampling with clamped borders, like the GPU sampler."""
    if image.ndim == 2:
        return map_coordinates(image, [y, x], order=1, mode="nearest").astype(np.float32)
    return np.stack([map_coordinates(image[..., c], [y, x], order=1, mode="nearest")
                     for c in range(image.shape[-1])], axis=-1).astype(np.float32)


def catmull_rom_sample(image: np.ndarray, x: np.ndarray, y: np.ndarray) -> np.ndarray:
    """Catmull-Rom (a = 0.5) sampling with clamped borders, as a 4x4 tap reference."""
    height, width = image.shape[:2]
    x0, y0 = np.floor(x), np.floor(y)
    fx, fy = (x - x0)[..., None], (y - y0)[..., None]

    def weights(f):
        f2, f3 = f * f, f * f * f
        return [(-0.5 * f3 + f2 - 0.5 * f), (1.5 * f3 - 2.5 * f2 + 1.0),
                (-1.5 * f3 + 2.0 * f2 + 0.5 * f), (0.5 * f3 - 0.5 * f2)]

    wx, wy = weights(fx), weights(fy)
    result = np.zeros(x.shape + image.shape[2:], dtype=np.float32)
    for j in range(4):
        yy = np.clip(y0.astype(np.int32) + j - 1, 0, height - 1)
        for i in range(4):
            xx = np.clip(x0.astype(np.int32) + i - 1, 0, width - 1)
            result += wx[i] * wy[j] * image[yy, xx]
    return result


def chain_velocity(c_velocity: np.ndarray, b_velocity: np.ndarray) -> np.ndarray:
    """Velocity from frame C to frame A through B (x -> x + v(x) in both game buffers)."""
    height, width = c_velocity.shape[:2]
    ys, xs = np.mgrid[0:height, 0:width].astype(np.float32)
    mx, my = xs + c_velocity[..., 0], ys + c_velocity[..., 1]
    second = np.stack([_sample(b_velocity[..., k].copy(), mx, my) for k in range(2)], axis=-1)
    return c_velocity + second


def dilate_by_depth(velocity: np.ndarray, depth: np.ndarray, radius: int) -> np.ndarray:
    """Per pixel, the velocity of the closest surface (largest reverse-Z) in the window."""
    height, width = depth.shape
    padded_depth = np.pad(depth, radius, mode="edge")
    padded_velocity = np.pad(velocity, ((radius, radius), (radius, radius), (0, 0)), mode="edge")
    best = depth.copy()
    result = velocity.copy()
    for dy in range(-radius, radius + 1):
        for dx in range(-radius, radius + 1):
            window = (slice(radius + dy, radius + dy + height), slice(radius + dx, radius + dx + width))
            closer = padded_depth[window] > best
            best = np.where(closer, padded_depth[window], best)
            result = np.where(closer[..., None], padded_velocity[window], result)
    return result


def _smoothstep(low: float, high: float, value: np.ndarray) -> np.ndarray:
    scaled = np.clip((value - low) / (high - low), 0.0, 1.0)
    return scaled * scaled * (3.0 - 2.0 * scaled)


def _nearest(image: np.ndarray, x: np.ndarray, y: np.ndarray) -> np.ndarray:
    height, width = image.shape[:2]
    return image[np.clip(np.floor(y + 0.5).astype(np.int32), 0, height - 1),
                 np.clip(np.floor(x + 0.5).astype(np.int32), 0, width - 1)]


def interpolate(previous: np.ndarray, current: np.ndarray, presented: np.ndarray, flow: np.ndarray, *,
                t: float = 0.5, consistency_low: float = 0.03, consistency_high: float = 0.12,
                hud_threshold: float = 0.05, depth_previous: np.ndarray | None = None,
                depth_current: np.ndarray | None = None, occlusion_low: float = 0.10,
                occlusion_high: float = 0.30, fallback_to: str = "current", cubic: bool = False) -> np.ndarray:
    height, width = current.shape[:2]
    ys, xs = np.mgrid[0:height, 0:width].astype(np.float32)

    def flow_at(x: np.ndarray, y: np.ndarray) -> np.ndarray:
        return flow[np.clip(np.floor(y + 0.5).astype(np.int32), 0, height - 1),
                    np.clip(np.floor(x + 0.5).astype(np.int32), 0, width - 1)]

    first = flow_at(xs, ys)
    moved = flow_at(xs - (1 - t) * first[..., 0], ys - (1 - t) * first[..., 1])

    sample = (lambda image, x, y: catmull_rom_sample(image, x, y)) if cubic else _sample
    from_previous = sample(previous, xs + t * moved[..., 0], ys + t * moved[..., 1])
    from_current = sample(current, xs - (1 - t) * moved[..., 0], ys - (1 - t) * moved[..., 1])
    disagreement = np.abs(from_previous - from_current).max(axis=-1)
    fallback = _smoothstep(consistency_low, consistency_high, disagreement)[..., None]
    warped = from_previous * (1 - t) + from_current * t
    if depth_previous is not None:
        depth_at_previous = _nearest(depth_previous, xs + t * moved[..., 0], ys + t * moved[..., 1])
        depth_at_current = _nearest(depth_current, xs - (1 - t) * moved[..., 0], ys - (1 - t) * moved[..., 1])
        mismatch = np.abs(depth_at_current - depth_at_previous) / np.maximum(
            np.maximum(depth_at_current, depth_at_previous), 1e-7)
        occluded = _smoothstep(occlusion_low, occlusion_high, mismatch)[..., None]
        warped = warped * (1 - occluded) + from_current * occluded
    if fallback_to == "current":
        safe = from_current
    elif fallback_to == "blend":
        safe = (1 - t) * previous + t * current
    else:
        safe = warped
    generated = warped * (1 - fallback) + safe * fallback

    difference = np.abs(presented - np.clip(current, 0.0, 1.0)).max(axis=-1)
    is_hud = (difference > hud_threshold)[..., None]
    return np.where(is_hud, presented, generated).astype(np.float32)
