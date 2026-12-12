"""Value types shared by the benchmark tools: a recorded frame, a ground-truth triplet and where frames come from.

Holds data only; it does not load dumps, score frames or run a generator.
"""

from dataclasses import dataclass
from typing import Protocol

import numpy as np
from numpy.typing import NDArray


@dataclass(frozen=True, slots=True, kw_only=True)
class Frame:
    """One recorded real frame: float RGB without HUD, flow in pixels, reverse-Z depth and the presented RGB."""

    hudless: NDArray[np.float32]
    velocity: NDArray[np.float32]
    depth: NDArray[np.float32]
    swapchain: NDArray[np.uint8]


@dataclass(frozen=True, slots=True, kw_only=True, eq=False)
class Triplet:
    """What a generator is given for the real frame `frame_index`, plus the ground truth to score it against."""

    frame_index: int
    previous: NDArray[np.float32]
    current: NDArray[np.float32]
    velocity: NDArray[np.float32]
    depth_previous: NDArray[np.float32]
    depth_current: NDArray[np.float32]
    presented: NDArray[np.uint8]
    truth: NDArray[np.float32]
    truth_swapchain: NDArray[np.uint8]
    truth_depth: NDArray[np.float32]
    truth_velocity: NDArray[np.float32]
    composed_valid: NDArray[np.bool_]
    naive_velocity: NDArray[np.float32]


class FrameSource(Protocol):
    """Anything that can return the real frame with a given index."""

    def frame(self, frame_index: int) -> Frame:
        """Returns the real frame `frame_index`."""
        ...
