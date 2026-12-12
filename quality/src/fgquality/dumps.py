"""Recorded dump files on disk: locating them, decoding them into frames, listing the benchmark pairs.

A `DumpDirectory` is a `FrameSource`. It does not compute metrics and does not read the environment; the command-line
entry points decide which directory to open.
"""

import functools
import json
from collections.abc import Collection
from importlib import resources
from pathlib import Path
from typing import Any

import numpy as np
from numpy.typing import NDArray

from fgquality.domain import Frame

REPOSITORY_ROOT = Path(__file__).resolve().parents[3]
DEFAULT_DATA = REPOSITORY_ROOT / "data" / "diag" / "163060"
DEFAULT_PAIRS = Path(str(resources.files("fgquality") / "data" / "pairs.json"))
FRAME_HEIGHT = 800
FRAME_WIDTH = 1280
FRAME_CACHE_SIZE = 12


def _unpack_channel(bits: NDArray[Any], exponent_bits: int, mantissa_bits: int) -> NDArray[np.float32]:
    exponent = (bits >> mantissa_bits) & ((1 << exponent_bits) - 1)
    mantissa = (bits & ((1 << mantissa_bits) - 1)).astype(np.float32)
    return np.where(
        exponent == 0,
        np.exp2(-14.0) * mantissa / (1 << mantissa_bits),
        np.exp2(exponent.astype(np.float32) - 15) * (1 + mantissa / (1 << mantissa_bits)),
    ).astype(np.float32)


def decode_b10g11r11(packed: NDArray[np.uint32]) -> NDArray[np.float32]:
    """Unpacks B10G11R11 unsigned-float pixels into a height x width x 3 float32 RGB image."""
    packed = packed.astype(np.uint32)
    return np.stack(
        [
            _unpack_channel(packed & 0x7FF, 5, 6),
            _unpack_channel((packed >> 11) & 0x7FF, 5, 6),
            _unpack_channel((packed >> 22) & 0x3FF, 5, 5),
        ],
        -1,
    )


def load_pairs(pairs_path: Path = DEFAULT_PAIRS, scenes: Collection[str] | None = None) -> dict[str, list[int]]:
    """Reads a pairs file and returns the frame numbers of each scene, optionally only of the listed scenes."""
    pairs = json.loads(pairs_path.read_text())
    return {scene: info["frames"] for scene, info in pairs.items() if scenes is None or scene in scenes}


class DumpDirectory:
    """A directory of `dump-<frame>-<kind>.raw` files; the most recently used frames stay in memory."""

    def __init__(self, root: Path, *, height: int = FRAME_HEIGHT, width: int = FRAME_WIDTH) -> None:
        """Opens `root` without reading it; frames are `height` x `width` pixels."""
        self.root = root
        self.height = height
        self.width = width
        self._cached_load = functools.lru_cache(maxsize=FRAME_CACHE_SIZE)(self._load)

    def path(self, frame_index: int, kind: str) -> Path:
        """File of the dump `kind` (copy_hudless, copy_velocity, copy_depth, swapchain) of a frame."""
        return self.root / f"dump-{frame_index:06d}-{kind}.raw"

    def frame(self, frame_index: int) -> Frame:
        """Loads, decodes and caches the frame; raises FileNotFoundError when a dump file is missing."""
        return self._cached_load(frame_index)

    def recorded_frames(self) -> list[int]:
        """Numbers of the frames that have a hudless dump, ascending."""
        names = sorted(self.root.glob("dump-*-copy_hudless.raw"))
        return [int(name.name.split("-")[1]) for name in names]

    def _load(self, frame_index: int) -> Frame:
        shape = (self.height, self.width)
        hudless = decode_b10g11r11(np.fromfile(self.path(frame_index, "copy_hudless"), np.uint32).reshape(shape))
        velocity = (
            np.fromfile(self.path(frame_index, "copy_velocity"), np.float16).reshape(*shape, 2).astype(np.float32)
        )
        depth = np.fromfile(self.path(frame_index, "copy_depth"), np.float32).reshape(shape)
        swapchain = np.fromfile(self.path(frame_index, "swapchain"), np.uint8).reshape(*shape, 4)[..., [2, 1, 0]].copy()
        return Frame(hudless=hudless, velocity=velocity, depth=depth, swapchain=swapchain)
