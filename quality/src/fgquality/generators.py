"""Baseline generators that every real generator must beat: a 50/50 blend and copies of one real frame.

Every generator has the plug-in signature
    fn(prev_hudless, cur_hudless, velocity, depth_previous, depth_current, presented) -> HxWx3 uint8 RGB
(prev/cur float32 HxWx3 in [0,1], velocity float32 HxWx2 current->previous in pixels over the WHOLE
prev..cur interval, depths float32 HxW reverse-Z, presented uint8 HxWx3 of the current frame).
Image size comes from the inputs. It does not load dumps, compute metrics or reproduce the production shaders:
use `evaluate --generator-cmd` with fg-bench for those.
"""

import numpy as np
from numpy.typing import NDArray


def blend50(
    previous: NDArray[np.float32],
    current: NDArray[np.float32],
    velocity: NDArray[np.float32],
    depth_previous: NDArray[np.float32],
    depth_current: NDArray[np.float32],
    presented: NDArray[np.uint8],
) -> NDArray[np.uint8]:
    return np.round(np.clip(0.5 * previous + 0.5 * current, 0, 1) * 255).astype(np.uint8)


def copy_cur(
    previous: NDArray[np.float32],
    current: NDArray[np.float32],
    velocity: NDArray[np.float32],
    depth_previous: NDArray[np.float32],
    depth_current: NDArray[np.float32],
    presented: NDArray[np.uint8],
) -> NDArray[np.uint8]:
    return np.round(np.clip(current, 0, 1) * 255).astype(np.uint8)


def copy_prev(
    previous: NDArray[np.float32],
    current: NDArray[np.float32],
    velocity: NDArray[np.float32],
    depth_previous: NDArray[np.float32],
    depth_current: NDArray[np.float32],
    presented: NDArray[np.uint8],
) -> NDArray[np.uint8]:
    return np.round(np.clip(previous, 0, 1) * 255).astype(np.uint8)


GENERATORS = {
    "blend50": blend50,
    "copy-cur": copy_cur,
    "copy-prev": copy_prev,
}
