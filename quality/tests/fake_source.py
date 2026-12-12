"""A small deterministic `FrameSource` for fast unit tests: byte-exact colours, one moving block over a sky."""

import numpy as np
from fgquality.domain import Frame

SMALL_HEIGHT = 24
SMALL_WIDTH = 32
BLOCK_SIZE = 8
BLOCK_STEP = 2
BLOCK_DEPTH = 0.8
BACKGROUND_DEPTH = 0.3
BYTE_MAX = 255.0


class FakeSource:
    """Frames of `height` x `width` pixels; frame i has the block `BLOCK_STEP * i` pixels from the left edge."""

    def __init__(self, height: int = SMALL_HEIGHT, width: int = SMALL_WIDTH) -> None:
        """Sets the frame size in pixels."""
        self.height = height
        self.width = width

    def frame(self, frame_index: int) -> Frame:
        """Builds frame `frame_index`; the block moves right by `BLOCK_STEP` pixels per frame."""
        rows, columns = np.mgrid[0 : self.height, 0 : self.width]
        swapchain = np.stack([columns * 255 // self.width, rows * 255 // self.height, np.full_like(rows, 90)], axis=-1)
        depth = np.full((self.height, self.width), BACKGROUND_DEPTH, np.float32)
        velocity = np.zeros((self.height, self.width, 2), np.float32)
        left = BLOCK_STEP * frame_index % (self.width - BLOCK_SIZE)
        block = (slice(8, 8 + BLOCK_SIZE), slice(left, left + BLOCK_SIZE))
        swapchain[block] = (230, 40, 20)
        depth[block] = BLOCK_DEPTH
        velocity[block] = (-float(BLOCK_STEP), 0.0)
        swapchain = swapchain.astype(np.uint8)
        return Frame(
            hudless=swapchain.astype(np.float32) / BYTE_MAX,
            velocity=velocity,
            depth=depth,
            swapchain=swapchain,
        )
