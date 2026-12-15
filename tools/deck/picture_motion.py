"""Tells whether two screenshots differ enough to prove the camera is moving.

Usage: picture_motion.py <first.png> <second.png>. Prints the mean absolute difference of the
lower part of the picture (the overlay sits at the top) relative to its mean brightness, then the
brightness, and exits 0 when both the absolute and the relative difference reach their minimum, 1
otherwise. A still dark scene shows a relative 0.3 but an absolute 5 (video noise); a moving one
shows at least 10 absolute.
"""

import sys
from pathlib import Path

import numpy as np
from PIL import Image

OVERLAY_ROWS = 150
MOVING_RATIO = 0.12
MOVING_DIFFERENCE = 6.0
EXPECTED_ARGUMENTS = 3


def differences(first: Path, second: Path) -> tuple[float, float, float]:
    pictures = [np.asarray(Image.open(path).convert("L"), dtype=np.float32)[OVERLAY_ROWS:] for path in (first, second)]
    brightness = float(pictures[0].mean())
    absolute = float(np.abs(pictures[0] - pictures[1]).mean())
    return absolute, absolute / max(brightness, 1.0), brightness


def main() -> int:
    if len(sys.argv) != EXPECTED_ARGUMENTS:
        print(__doc__)
        return 2
    absolute, ratio, brightness = differences(Path(sys.argv[1]), Path(sys.argv[2]))
    print(f"{ratio:.2f} {brightness:.1f}")
    return 0 if ratio >= MOVING_RATIO and absolute >= MOVING_DIFFERENCE else 1


if __name__ == "__main__":
    sys.exit(main())
