"""Static-pixel detection: pixels identical in both real frames are copied, not interpolated."""

import numpy as np


def static_mask(previous: np.ndarray, current: np.ndarray, threshold: float = 2 / 255) -> np.ndarray:
    return np.abs(previous - current).max(axis=2) < threshold


def preserve_static(generated: np.ndarray, current: np.ndarray, mask: np.ndarray) -> np.ndarray:
    return np.where(mask[..., None], current, generated)
