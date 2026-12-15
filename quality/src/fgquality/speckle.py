"""Speckle: isolated dots in a generated frame that the real frame does not have (black dots, confetti, noise).

A pixel is a dot when its luma differs from the 3 x 3 median around it by more than SPECKLE_THRESHOLD. The score is
the share of pixels that are dots in the generated frame and not in the real one. It does not see ghosting or shifted
edges.
"""

import numpy as np
from numpy.typing import NDArray

from fgquality.imaging import luma_rec601

SPECKLE_THRESHOLD = 0.06
NEIGHBOURHOOD = 3


def median_filter(luma: NDArray[np.float32]) -> NDArray[np.float32]:
    """Median over the 3 x 3 neighbourhood of every pixel; edges repeat."""
    height, width = luma.shape
    padded = np.pad(luma, NEIGHBOURHOOD // 2, mode="edge")
    shifted = [
        padded[row : row + height, column : column + width]
        for row in range(NEIGHBOURHOOD)
        for column in range(NEIGHBOURHOOD)
    ]
    return np.median(np.stack(shifted), axis=0).astype(np.float32)


def dots(image: NDArray[np.float32]) -> NDArray[np.bool_]:
    """Pixels whose luma is far from the median of their neighbourhood."""
    luma = luma_rec601(image)
    return np.abs(luma - median_filter(luma)) > SPECKLE_THRESHOLD


def speckle(truth: NDArray[np.float32], generated: NDArray[np.float32]) -> float:
    """Share of pixels that are dots in `generated` and not in `truth` (images in 0..1)."""
    return float(np.mean(dots(generated) & ~dots(truth)))
