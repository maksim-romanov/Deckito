"""Runs the `fg-bench` executable (the production generator on the GPU) on recorded dump files.

One argv layout serves every tool; per-tool differences are the `layer` and `extra` arguments. It does not decide which
frames to generate or how to score them.
"""

import subprocess
from collections.abc import Sequence
from dataclasses import dataclass
from pathlib import Path

import numpy as np
from numpy.typing import NDArray

from fgquality.dumps import FRAME_HEIGHT, FRAME_WIDTH, REPOSITORY_ROOT, DumpDirectory

DEFAULT_BENCH = REPOSITORY_ROOT / "target" / "release" / "fg-bench"
OUTPUT_CHANNELS = 4


@dataclass(frozen=True, slots=True, kw_only=True)
class BenchInput:
    """The six input files of one fg-bench run."""

    previous: Path
    current: Path
    velocity: Path
    presented: Path
    depth_previous: Path
    depth_current: Path


def bench_input(dumps: DumpDirectory, previous: int, current: int, velocity: Path) -> BenchInput:
    """Inputs for generating between dump frames `previous` and `current` with the flow in `velocity`."""
    return BenchInput(
        previous=dumps.path(previous, "copy_hudless"),
        current=dumps.path(current, "copy_hudless"),
        velocity=velocity,
        presented=dumps.path(current, "swapchain"),
        depth_previous=dumps.path(previous, "copy_depth"),
        depth_current=dumps.path(current, "copy_depth"),
    )


@dataclass(frozen=True, slots=True, kw_only=True)
class BenchRunner:
    """The fg-bench executable, the output frame size and the extra arguments appended to every run."""

    executable: Path
    height: int = FRAME_HEIGHT
    width: int = FRAME_WIDTH
    extra: Sequence[str] = ()

    def run(self, files: BenchInput, *, output: Path, t: float, layer: int | None = None) -> NDArray[np.uint8]:
        """Generates the frame at moment `t` and returns it as height x width x 3 uint8 RGB.

        `layer` selects a debug layer of the generator. Raises CalledProcessError if fg-bench fails.
        """
        command = [
            str(self.executable),
            "--previous",
            str(files.previous),
            "--current",
            str(files.current),
            "--velocity",
            str(files.velocity),
            "--presented",
            str(files.presented),
            "--depth-previous",
            str(files.depth_previous),
            "--depth-current",
            str(files.depth_current),
            "--output",
            str(output),
            "--t",
            repr(t),
            "--iterations",
            "1",
            *([] if layer is None else ["--layer", str(layer)]),
            *self.extra,
        ]
        subprocess.run(command, check=True, capture_output=True)
        return np.fromfile(output, np.uint8).reshape(self.height, self.width, OUTPUT_CHANNELS)[..., :3]
