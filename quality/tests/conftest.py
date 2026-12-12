"""Session fixtures for the golden tests: seeded synthetic dumps, a pairs file and a fake `fg-bench` wrapper.

Frame content is synthetic and deterministic; it does not resemble a real recording beyond its file layout.
"""

import json
import stat
import sys
from dataclasses import dataclass
from pathlib import Path

import numpy as np
import pytest
from numpy.typing import NDArray

HEIGHT = 800
WIDTH = 1280
SKY_ROWS = 200
BLOCK_SPEED = 12
BLOCK_CYCLE = 40
HUD_BOX = (slice(20, 60), slice(20, 220))
SYNTHETIC_FRAMES = range(8, 17)
SYNTHETIC_PAIRS = {"a": {"frames": [10, 11], "composed_median": 1.0}, "b": {"frames": [13], "composed_median": 2.0}}
PACKAGED_FRAME_STARTS = (8393, 187487, 210040)
PACKAGED_FRAME_COUNT = 4
EXPONENT_BITS = 5
EXPONENT_BIAS = 15
SMALLEST_NORMAL = 2.0**-14

_ROW_INDEX, _COLUMN_INDEX = np.mgrid[0:HEIGHT, 0:WIDTH].astype(np.float32)


@dataclass(frozen=True, slots=True, kw_only=True)
class DumpSet:
    """A directory of dump files and the pairs file that lists its scenes."""

    directory: Path
    pairs_path: Path

    @property
    def data_variable(self) -> str:
        """Value for FG_DATA: the directory with a trailing slash."""
        return f"{self.directory}/"


def encode_channel(values: NDArray[np.float32], mantissa_bits: int) -> NDArray[np.uint32]:
    """Packs non-negative floats below 2 into an unsigned small float with a 5-bit exponent."""
    scale = 1 << mantissa_bits
    clamped = np.maximum(values, 0.0)
    exponent = np.floor(np.log2(np.maximum(clamped, SMALLEST_NORMAL))).astype(np.int32)
    normal_mantissa = np.rint((clamped / np.exp2(exponent.astype(np.float32)) - 1.0) * scale)
    subnormal_mantissa = np.rint(clamped / SMALLEST_NORMAL * scale)
    is_normal = clamped >= SMALLEST_NORMAL
    mantissa = np.where(is_normal, normal_mantissa, subnormal_mantissa)
    mantissa = np.clip(mantissa, 0, scale - 1).astype(np.uint32)
    biased = np.where(is_normal, exponent + EXPONENT_BIAS, 0).astype(np.uint32)
    return (biased << mantissa_bits) | mantissa


def encode_b10g11r11(rgb: NDArray[np.float32]) -> NDArray[np.uint32]:
    """Packs float RGB in [0, 1] into the B10G11R11 layout that the dumps use."""
    red = encode_channel(rgb[..., 0], 6)
    green = encode_channel(rgb[..., 1], 6)
    blue = encode_channel(rgb[..., 2], 5)
    return red | (green << np.uint32(11)) | (blue << np.uint32(22))


def synthetic_frame(frame_index: int) -> dict[str, NDArray[np.generic]]:
    """Seeded dump content for one frame: gradients, two moving blocks, a sky band and a HUD box."""
    rng = np.random.default_rng(frame_index)
    shift = BLOCK_SPEED * (frame_index % BLOCK_CYCLE)
    hudless = np.stack(
        [_COLUMN_INDEX / WIDTH, _ROW_INDEX / HEIGHT, 0.5 + 0.2 * np.sin(_COLUMN_INDEX / 90.0)], axis=-1
    ).astype(np.float32)
    depth = (0.2 + 0.3 * _COLUMN_INDEX / WIDTH).astype(np.float32)
    depth[:SKY_ROWS] = 0.0
    velocity = np.stack([np.full((HEIGHT, WIDTH), -1.0), np.full((HEIGHT, WIDTH), 0.5)], axis=-1).astype(np.float32)
    velocity += 0.05 * rng.standard_normal((HEIGHT, WIDTH, 2), dtype=np.float32)
    blocks = ((300 + shift, 400, 90, 70, (0.9, 0.2, 0.1)), (700 - shift // 2, 500, 120, 90, (0.1, 0.8, 0.3)))
    for left, top, width, height, colour in blocks:
        window = (slice(top, top + height), slice(left, left + width))
        hudless[window] = colour
        depth[window] = 0.8
        velocity[window] = (-float(BLOCK_SPEED), 0.0)
    hudless += 0.01 * rng.standard_normal(hudless.shape, dtype=np.float32)
    hudless = np.clip(hudless, 0.0, 1.0)
    swapchain = np.empty((HEIGHT, WIDTH, 4), np.uint8)
    swapchain[..., :3] = np.rint(hudless[..., ::-1] * 255.0).astype(np.uint8)
    swapchain[..., 3] = 255
    swapchain[HUD_BOX] = 255
    return {
        "copy_hudless": encode_b10g11r11(hudless),
        "copy_velocity": velocity.astype(np.float16),
        "copy_depth": depth,
        "swapchain": swapchain,
    }


def write_frames(directory: Path, frame_indices: list[int]) -> None:
    """Writes the four dump files of each listed frame into `directory`."""
    directory.mkdir(parents=True, exist_ok=True)
    for frame_index in frame_indices:
        for kind, content in synthetic_frame(frame_index).items():
            content.tofile(directory / f"dump-{frame_index:06d}-{kind}.raw")


@pytest.fixture(scope="session")
def synthetic_dumps(tmp_path_factory: pytest.TempPathFactory) -> DumpSet:
    """Frames 8 to 16 and a two-scene pairs file."""
    directory = tmp_path_factory.mktemp("synthetic-dumps")
    write_frames(directory, list(SYNTHETIC_FRAMES))
    pairs_path = directory.parent / "synthetic-pairs.json"
    pairs_path.write_text(json.dumps(SYNTHETIC_PAIRS))
    return DumpSet(directory=directory, pairs_path=pairs_path)


@pytest.fixture(scope="session")
def packaged_dumps(tmp_path_factory: pytest.TempPathFactory) -> DumpSet:
    """Dumps at the frame numbers listed in the packaged pairs.json, for tools that read it directly."""
    directory = tmp_path_factory.mktemp("packaged-dumps")
    frame_indices = [start + offset for start in PACKAGED_FRAME_STARTS for offset in range(PACKAGED_FRAME_COUNT)]
    write_frames(directory, frame_indices)
    return DumpSet(directory=directory, pairs_path=directory / "unused.json")


@pytest.fixture(scope="session")
def fake_bench(tmp_path_factory: pytest.TempPathFactory) -> Path:
    """Executable that stands in for fg-bench."""
    script = tmp_path_factory.mktemp("fake-bench") / "fg-bench"
    fake_bench_module = Path(__file__).with_name("fake_bench.py")
    script.write_text(f"#!/bin/sh\nexec '{sys.executable}' '{fake_bench_module}' \"$@\"\n")
    script.chmod(script.stat().st_mode | stat.S_IXUSR)
    return script
