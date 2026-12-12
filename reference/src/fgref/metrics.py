"""Image and flow quality metrics (PSNR, SSIM, end-point error, flicker, gradient error).

Pure functions on arrays: no loading of frames and no printing.
"""

import numpy as np
from numpy.typing import NDArray
from skimage.metrics import structural_similarity

PERFECT_MEAN_SQUARED_ERROR = 1e-10
PERFECT_PSNR_DB = 100.0


def _select(image: np.ndarray, mask: np.ndarray | None, crop: int) -> np.ndarray:
    if crop:
        image = image[crop:-crop, crop:-crop]
        mask = None if mask is None else mask[crop:-crop, crop:-crop]
    return image if mask is None else image[mask]


def psnr(estimate: np.ndarray, truth: np.ndarray, mask: np.ndarray | None = None, crop: int = 0) -> float:
    error = _select(estimate - truth, mask, crop)
    if error.size == 0:
        return float("nan")
    mean_squared_error = float(np.mean(error**2))
    if mean_squared_error < PERFECT_MEAN_SQUARED_ERROR:
        return PERFECT_PSNR_DB
    return float(10 * np.log10(1.0 / mean_squared_error))


def ssim(estimate: np.ndarray, truth: np.ndarray, crop: int = 0) -> float:
    if crop:
        estimate, truth = estimate[crop:-crop, crop:-crop], truth[crop:-crop, crop:-crop]
    return float(structural_similarity(estimate, truth, channel_axis=2, data_range=1.0))


def endpoint_error(flow: np.ndarray, truth: np.ndarray, mask: np.ndarray | None = None, crop: int = 0) -> float:
    error = _select(np.linalg.norm(flow - truth, axis=2), mask, crop)
    return float("nan") if error.size == 0 else float(error.mean())


def edge_mask(image: np.ndarray, fraction: float = 0.1) -> np.ndarray:
    import cv2

    gray = image.mean(axis=2).astype(np.float32)
    magnitude = np.hypot(cv2.Sobel(gray, cv2.CV_32F, 1, 0), cv2.Sobel(gray, cv2.CV_32F, 0, 1))
    return magnitude >= np.quantile(magnitude, 1 - fraction)


def inconsistency_mask(forward_flow: np.ndarray, backward_flow: np.ndarray, threshold: float = 1.5) -> np.ndarray:
    """Pixels where forward and backward flow disagree: likely occlusions."""
    import cv2

    height, width = forward_flow.shape[:2]
    xs, ys = np.meshgrid(np.arange(width, dtype=np.float32), np.arange(height, dtype=np.float32))
    sampled = cv2.remap(
        backward_flow,
        xs + forward_flow[..., 0],
        ys + forward_flow[..., 1],
        interpolation=cv2.INTER_LINEAR,
        borderMode=cv2.BORDER_REPLICATE,
    )
    return np.linalg.norm(forward_flow + sampled, axis=2) > threshold


def flicker(generated: list[np.ndarray], truth: list[np.ndarray]) -> float:
    """Mean error of frame-to-frame change between consecutive generated frames versus the truth."""
    return float(
        np.mean(
            [
                np.abs((generated[index + 1] - generated[index]) - (truth[index + 1] - truth[index])).mean()
                for index in range(len(generated) - 1)
            ]
        )
    )


def gradient_error(estimate: np.ndarray, truth: np.ndarray, mask: np.ndarray | None = None) -> float:
    """Mean absolute difference of luma gradient magnitude: penalises blur and double edges."""

    def magnitude(image: NDArray[np.float32]) -> NDArray[np.float32]:
        luma = image[..., 0] * 0.299 + image[..., 1] * 0.587 + image[..., 2] * 0.114
        gradient_y, gradient_x = np.gradient(luma)
        return np.hypot(gradient_x, gradient_y)

    difference = np.abs(magnitude(estimate) - magnitude(truth))
    return float(difference.mean() if mask is None else difference[mask].mean())
