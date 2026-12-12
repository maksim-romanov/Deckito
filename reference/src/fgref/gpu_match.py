"""Gate: GPU output of fg-bench against the numpy mirror on recorded frames.

python -m fgref.gpu_match DUMP_DIR FIRST_FRAME [FIRST_FRAME ...]    (runs fg-bench, exit code 1 on failure)

The mirror is quantised to 8 bit first, so agreement is judged on the pixel-difference distribution,
not on mean PSNR (8-bit output alone caps PSNR against a float mirror at about 58.9 dB).
"""

import os
import subprocess
import sys
import tempfile
from dataclasses import dataclass, replace
from pathlib import Path
from typing import TypedDict, Unpack

import numpy as np
from numpy.typing import NDArray

from fgref.dumps import HEIGHT, WIDTH, dump_path, load_frame
from fgref.mvgen import GeneratorInputs, GeneratorOptions, generate_frame

BENCH = Path(__file__).resolve().parents[3] / "target" / "release" / "fg-bench"
MOLTENVK = {
    "VK_ICD_FILENAMES": "/opt/homebrew/etc/vulkan/icd.d/MoltenVK_icd.json",
    "DYLD_LIBRARY_PATH": "/opt/homebrew/lib",
}

MAX_FRACTION_OVER_2 = 0.0002
MAX_FRACTION_OVER_8 = 0.00001
MAX_MEAN_ABSOLUTE = 0.05
MIN_MOTION = 2.0


class MirrorOptions(TypedDict, total=False):
    """Overrides of the GeneratorOptions fields that the mirror accepts."""

    t: float
    edge_threshold: float
    edge_consistency: float
    leak_threshold: float
    far_tolerance: float
    consistency_low: float
    consistency_high: float
    hud_threshold: float
    occlusion_low: float
    occlusion_high: float
    vignette: float


@dataclass
class Agreement:
    """Difference between the Python mirror and the GPU output.

    Reports fractions of pixels off by more than 2/255 and 8/255, mean absolute error (0 to 255 scale) and PSNR in dB.
    """

    fraction_over_2: float
    fraction_over_8: float
    mean_absolute: float
    psnr: float

    def passes(self) -> bool:
        return (
            self.fraction_over_2 <= MAX_FRACTION_OVER_2
            and self.fraction_over_8 <= MAX_FRACTION_OVER_8
            and self.mean_absolute <= MAX_MEAN_ABSOLUTE
        )

    def describe(self) -> str:
        return (
            f">2/255: {100 * self.fraction_over_2:.3f}%  >8/255: {100 * self.fraction_over_8:.4f}%  "
            f"mean {self.mean_absolute:.3f}/255  PSNR {self.psnr:.2f} dB"
        )


def quantise(image: np.ndarray) -> np.ndarray:
    return np.round(np.clip(image, 0.0, 1.0) * 255.0) / 255.0


def mirror_output(
    directory: str, first_frame_index: int, flow_scale: float = 1.0, **options: Unpack[MirrorOptions]
) -> NDArray[np.float32]:
    """Runs the Python mirror of the three GPU passes on a recorded pair.

    Returns the generated frame quantised to 8 bits (float RGB, 0 to 1).
    """
    previous = load_frame(directory, first_frame_index)
    current = load_frame(directory, first_frame_index + 1)
    inputs = GeneratorInputs(
        previous=previous["color"],
        current=current["color"],
        presented=current["presented"],
        velocity=current["velocity"] * np.float32(flow_scale),
        depth_previous=previous["depth"],
        depth_current=current["depth"],
    )
    return quantise(generate_frame(inputs, replace(GeneratorOptions(), **options)))


def agreement(actual: np.ndarray, expected: np.ndarray) -> Agreement:
    difference = np.abs(actual - expected)
    worst = difference.max(axis=-1)
    mean_squared_error = float(np.mean(difference**2))
    return Agreement(
        float((worst > 2 / 255).mean()),
        float((worst > 8 / 255).mean()),
        float(difference.mean() * 255),
        10 * np.log10(1 / max(mean_squared_error, 1e-12)),
    )


def bench_output(directory: str, first_frame_index: int) -> np.ndarray:
    """Runs fg-bench on a recorded pair and returns the generated frame as float RGB, 0 to 1.

    Raises CalledProcessError if fg-bench fails.
    """
    with tempfile.TemporaryDirectory() as scratch_directory:
        output = Path(scratch_directory) / "output.rgba"
        second_frame_index = first_frame_index + 1
        command = [
            str(BENCH),
            "--previous",
            dump_path(directory, first_frame_index, "copy_hudless"),
            "--current",
            dump_path(directory, second_frame_index, "copy_hudless"),
            "--velocity",
            dump_path(directory, second_frame_index, "copy_velocity"),
            "--presented",
            dump_path(directory, second_frame_index, "swapchain"),
            "--depth-previous",
            dump_path(directory, first_frame_index, "copy_depth"),
            "--depth-current",
            dump_path(directory, second_frame_index, "copy_depth"),
            "--output",
            str(output),
            "--iterations",
            "1",
        ]
        subprocess.run(command, check=True, capture_output=True, env={**os.environ, **MOLTENVK})
        return np.fromfile(output, dtype=np.uint8).reshape(HEIGHT, WIDTH, 4)[..., :3].astype(np.float32) / 255


def mean_motion(directory: str, first_frame_index: int) -> float:
    return float(np.abs(load_frame(directory, first_frame_index + 1)["velocity"]).mean())


def main() -> None:
    directory = sys.argv[1]
    failed = False
    for first_frame_index in map(int, sys.argv[2:]):
        result = agreement(bench_output(directory, first_frame_index), mirror_output(directory, first_frame_index))
        motion = mean_motion(directory, first_frame_index)
        weak_motion_note = (
            "" if motion >= MIN_MOTION else f"  (motion {motion:.1f} px: too static, flow errors stay hidden)"
        )
        print(f"{first_frame_index}: {'PASS' if result.passes() else 'FAIL'}  {result.describe()}{weak_motion_note}")
        failed |= not result.passes()
    sys.exit(1 if failed else 0)


if __name__ == "__main__":
    main()
