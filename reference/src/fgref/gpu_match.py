"""Gate: GPU output of fg-bench against the numpy mirror on recorded frames.

python -m fgref.gpu_match DUMP_DIR FIRST_FRAME [FIRST_FRAME ...]    (runs fg-bench, exit code 1 on failure)

The mirror is quantised to 8 bit first, so agreement is judged on the pixel-difference distribution,
not on mean PSNR (8-bit output alone caps PSNR against a float mirror at about 58.9 dB).
"""

import os
import subprocess
import sys
import tempfile
from dataclasses import dataclass
from pathlib import Path

import numpy as np

from fgref.dumps import HEIGHT, WIDTH, dump_path, load_frame
from fgref.mvgen import dilate_by_depth, interpolate

BENCH = Path(__file__).resolve().parents[3] / "target" / "release" / "fg-bench"
MOLTENVK = {"VK_ICD_FILENAMES": "/opt/homebrew/etc/vulkan/icd.d/MoltenVK_icd.json",
            "DYLD_LIBRARY_PATH": "/opt/homebrew/lib"}

MAX_FRACTION_OVER_2 = 0.0002
MAX_FRACTION_OVER_8 = 0.00001
MAX_MEAN_ABSOLUTE = 0.05
MIN_MOTION = 2.0


@dataclass
class Agreement:
    fraction_over_2: float
    fraction_over_8: float
    mean_absolute: float
    psnr: float

    def passes(self) -> bool:
        return (self.fraction_over_2 <= MAX_FRACTION_OVER_2 and self.fraction_over_8 <= MAX_FRACTION_OVER_8
                and self.mean_absolute <= MAX_MEAN_ABSOLUTE)

    def describe(self) -> str:
        return (f">2/255: {100 * self.fraction_over_2:.3f}%  >8/255: {100 * self.fraction_over_8:.4f}%  "
                f"mean {self.mean_absolute:.3f}/255  PSNR {self.psnr:.2f} dB")


def quantise(image: np.ndarray) -> np.ndarray:
    return np.round(np.clip(image, 0.0, 1.0) * 255.0) / 255.0


def mirror_output(directory: str, first: int, flow_scale: float = 1.0, **options) -> np.ndarray:
    previous = load_frame(directory, first)
    current = load_frame(directory, first + 1)
    flow = dilate_by_depth(current["velocity"], current["depth"], 2) * flow_scale
    return quantise(interpolate(previous["color"], current["color"], current["presented"], flow,
                                depth_previous=previous["depth"], depth_current=current["depth"], **options))


def agreement(actual: np.ndarray, expected: np.ndarray) -> Agreement:
    difference = np.abs(actual - expected)
    worst = difference.max(axis=-1)
    mse = float(np.mean(difference ** 2))
    return Agreement(float((worst > 2 / 255).mean()), float((worst > 8 / 255).mean()),
                     float(difference.mean() * 255), 10 * np.log10(1 / max(mse, 1e-12)))


def bench_output(directory: str, first: int) -> np.ndarray:
    with tempfile.TemporaryDirectory() as scratch:
        output = Path(scratch) / "output.rgba"
        second = first + 1
        command = [str(BENCH),
                   "--previous", dump_path(directory, first, "copy_hudless"),
                   "--current", dump_path(directory, second, "copy_hudless"),
                   "--velocity", dump_path(directory, second, "copy_velocity"),
                   "--presented", dump_path(directory, second, "swapchain"),
                   "--depth-previous", dump_path(directory, first, "copy_depth"),
                   "--depth-current", dump_path(directory, second, "copy_depth"),
                   "--output", str(output), "--iterations", "1"]
        subprocess.run(command, check=True, capture_output=True, env={**os.environ, **MOLTENVK})
        return np.fromfile(output, dtype=np.uint8).reshape(HEIGHT, WIDTH, 4)[..., :3].astype(np.float32) / 255


def mean_motion(directory: str, first: int) -> float:
    return float(np.abs(load_frame(directory, first + 1)["velocity"]).mean())


def main() -> None:
    directory = sys.argv[1]
    failed = False
    for first in map(int, sys.argv[2:]):
        result = agreement(bench_output(directory, first), mirror_output(directory, first))
        motion = mean_motion(directory, first)
        weak = "" if motion >= MIN_MOTION else f"  (motion {motion:.1f} px: too static, flow errors stay hidden)"
        print(f"{first}: {'PASS' if result.passes() else 'FAIL'}  {result.describe()}{weak}")
        failed |= not result.passes()
    sys.exit(1 if failed else 0)


if __name__ == "__main__":
    main()
