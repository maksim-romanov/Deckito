"""Gate: output of the shaders on a CPU Vulkan driver (lavapipe) against the local GPU.

python -m fgref.lavapipe_match DUMP_DIR LAVAPIPE_DIR FIRST_FRAME [FIRST_FRAME ...]    (exit code 1 on failure)

LAVAPIPE_DIR holds `lavapipe-<first frame>.rgba` files written by `quality/lavapipe/run.sh`. The criteria are
those of `gpu_match`; this module runs no containers and does not touch the numpy mirror.
"""

import sys
from pathlib import Path

import numpy as np

from fgref.dumps import HEIGHT, WIDTH
from fgref.gpu_match import agreement, bench_output


def lavapipe_output(directory: Path, first_frame_index: int) -> np.ndarray:
    """Reads the generated frame written by lavapipe as float RGB, 0 to 1."""
    raw = np.fromfile(directory / f"lavapipe-{first_frame_index}.rgba", dtype=np.uint8)
    return raw.reshape(HEIGHT, WIDTH, 4)[..., :3].astype(np.float32) / 255


def main() -> None:
    """Prints PASS or FAIL per frame and exits with 1 if any frame fails."""
    dump_directory, lavapipe_directory = sys.argv[1], Path(sys.argv[2])
    failed = False
    for first_frame_index in map(int, sys.argv[3:]):
        result = agreement(
            lavapipe_output(lavapipe_directory, first_frame_index), bench_output(dump_directory, first_frame_index)
        )
        print(f"{first_frame_index}: {'PASS' if result.passes() else 'FAIL'}  {result.describe()}")
        failed |= not result.passes()
    sys.exit(1 if failed else 0)


if __name__ == "__main__":
    main()
