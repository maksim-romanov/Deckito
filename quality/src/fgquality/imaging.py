"""Pure array math on images: sampling, filters, luma and the pixel-coordinate grid.

Image sizes come from the arrays; nothing here reads files or the environment.
"""

import functools
from typing import Any

import numpy as np
from numpy.typing import NDArray

COLOUR_IMAGE_NDIM = 3  # height x width x channels
BILINEAR_EDGE_MARGIN = 1.001
REC601_WEIGHTS = (0.299, 0.587, 0.114)
REC709_WEIGHTS = (0.2126, 0.7152, 0.0722)
BYTE_MAX = 255.0


@functools.cache
def grid(height: int, width: int) -> tuple[NDArray[np.float32], NDArray[np.float32]]:
    """Pixel coordinates of a `height` x `width` image as (y, x) float32 arrays; the result is read-only."""
    rows, columns = np.mgrid[0:height, 0:width].astype(np.float32)
    rows.setflags(write=False)
    columns.setflags(write=False)
    return rows, columns


def bilinear(image: NDArray[Any], sample_x: NDArray[Any], sample_y: NDArray[Any]) -> NDArray[Any]:
    """Clamp-to-edge bilinear at pixel-centre coordinates (pixel i sits at coordinate i)."""
    height, width = image.shape[:2]
    sample_x = np.clip(sample_x, 0, width - BILINEAR_EDGE_MARGIN)
    sample_y = np.clip(sample_y, 0, height - BILINEAR_EDGE_MARGIN)
    x0 = np.floor(sample_x).astype(np.int32)
    y0 = np.floor(sample_y).astype(np.int32)
    fraction_x = sample_x - x0
    fraction_y = sample_y - y0
    if image.ndim == COLOUR_IMAGE_NDIM:
        fraction_x = fraction_x[..., None]
        fraction_y = fraction_y[..., None]
    top_left = image[y0, x0]
    top_right = image[y0, x0 + 1]
    bottom_left = image[y0 + 1, x0]
    bottom_right = image[y0 + 1, x0 + 1]
    return (top_left * (1 - fraction_x) + top_right * fraction_x) * (1 - fraction_y) + (
        bottom_left * (1 - fraction_x) + bottom_right * fraction_x
    ) * fraction_y


def nearest(image: NDArray[Any], sample_x: NDArray[Any], sample_y: NDArray[Any]) -> NDArray[Any]:
    """Nearest-pixel lookup with edge clamp, same coordinate convention as `bilinear`."""
    height, width = image.shape[:2]
    x = np.clip(np.floor(sample_x + 0.5).astype(np.int32), 0, width - 1)
    y = np.clip(np.floor(sample_y + 0.5).astype(np.int32), 0, height - 1)
    return image[y, x]


def box_any(mask: NDArray[np.bool_], radius: int) -> NDArray[np.bool_]:
    """Binary dilation by a (2r+1)^2 square via summed-area table."""
    if radius <= 0:
        return mask.copy()
    padded = np.pad(mask.astype(np.int32), radius, mode="constant")
    summed_area = np.pad(np.cumsum(np.cumsum(padded, 0), 1), ((1, 0), (1, 0)))
    k = 2 * radius + 1
    totals = summed_area[k:, k:] - summed_area[:-k, k:] - summed_area[k:, :-k] + summed_area[:-k, :-k]
    return totals[: mask.shape[0], : mask.shape[1]] > 0


def _window(padded: NDArray[Any], axis: int, start: int, length: int) -> NDArray[Any]:
    index = [slice(None)] * padded.ndim
    index[axis] = slice(start, start + length)
    return padded[tuple(index)]


def maxpool(image: NDArray[Any], radius: int) -> NDArray[Any]:
    """Square max filter (2r+1) with edge clamp, separable."""
    pooled = image
    for axis in (0, 1):
        padded = np.pad(pooled, [(radius, radius) if i == axis else (0, 0) for i in range(pooled.ndim)], mode="edge")
        length = pooled.shape[axis]
        pooled = functools.reduce(np.maximum, (_window(padded, axis, shift, length) for shift in range(2 * radius + 1)))
    return pooled


def neighbour_max_diff(values: NDArray[Any]) -> NDArray[Any]:
    """Max over 4-neighbours of |value - neighbour| (values: height x width)."""
    difference = np.zeros_like(values)
    difference[:, 1:] = np.maximum(difference[:, 1:], np.abs(values[:, 1:] - values[:, :-1]))
    difference[:, :-1] = np.maximum(difference[:, :-1], np.abs(values[:, 1:] - values[:, :-1]))
    difference[1:] = np.maximum(difference[1:], np.abs(values[1:] - values[:-1]))
    difference[:-1] = np.maximum(difference[:-1], np.abs(values[1:] - values[:-1]))
    return difference


def luma_rec601(image: NDArray[Any]) -> NDArray[Any]:
    """Rec. 601 luma of a float RGB image; the weights of the halo metrics."""
    red, green, blue = REC601_WEIGHTS
    return red * image[..., 0] + green * image[..., 1] + blue * image[..., 2]


def luma_rec709(rgb: NDArray[Any]) -> NDArray[Any]:
    """Rec. 709 luma of an RGB image, uint8 or float; the weights of the wire and sweep metrics."""
    if rgb.dtype == np.uint8:
        rgb = rgb.astype(np.float32) / BYTE_MAX
    return rgb @ np.array(REC709_WEIGHTS, dtype=np.float32)


def sobel(gray: NDArray[Any]) -> NDArray[Any]:
    """Sobel gradient magnitude divided by 4, with edge-replicated borders."""
    padded = np.pad(gray, 1, mode="edge")
    gradient_x = (padded[:-2, 2:] + 2 * padded[1:-1, 2:] + padded[2:, 2:]) - (
        padded[:-2, :-2] + 2 * padded[1:-1, :-2] + padded[2:, :-2]
    )
    gradient_y = (padded[2:, :-2] + 2 * padded[2:, 1:-1] + padded[2:, 2:]) - (
        padded[:-2, :-2] + 2 * padded[:-2, 1:-1] + padded[:-2, 2:]
    )
    return np.hypot(gradient_x, gradient_y) / 4.0
