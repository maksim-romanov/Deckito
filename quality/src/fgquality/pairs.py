"""Pick benchmark triplets. Run once: uv run python -m fgquality.pairs (writes pairs.json).

Does not run any generator.
"""

import json
import os
from pathlib import Path
from typing import Any

import numpy as np

from fgquality.dumps import DEFAULT_DATA, DumpDirectory

SCENES = {"turn": (8310, 8399), "ride": (187470, 187505), "run": (210030, 210095)}
BLOCK = {"turn": 6, "ride": 6, "run": 8}
TARGET_COMPOSED_MEDIAN = {"turn": 100.0, "ride": 40.0, "run": 40.0}
REGULAR_SHARE_MIN = 0.42
REGULAR_SHARE_MAX = 0.58


def speeds(dumps: DumpDirectory, first_frame: int, last_frame: int) -> dict[int, float]:
    median_speeds = {}
    for frame_index in range(first_frame, last_frame + 1):
        velocity = (
            np.fromfile(dumps.path(frame_index, "copy_velocity"), np.float16)
            .reshape(dumps.height, dumps.width, 2)
            .astype(np.float32)
        )
        median_speeds[frame_index] = float(np.median(np.hypot(velocity[..., 0], velocity[..., 1])))
    return median_speeds


def regular(frame_speeds: dict[int, float], frame_index: int) -> bool:
    """Frame P sits at ~t=0.5 between P-1 and P+1 if the camera moved equally far in both steps."""
    before, after = frame_speeds[frame_index], frame_speeds[frame_index + 1]
    return REGULAR_SHARE_MIN <= before / (before + after) <= REGULAR_SHARE_MAX


def choose(dumps: DumpDirectory) -> dict[str, dict[str, Any]]:
    """Picks, per scene, the block of consecutive frames whose composed motion is closest to the target median.

    Raises ValueError if a scene has no regular block.
    """
    chosen = {}
    for scene, (first_frame, last_frame) in SCENES.items():
        frame_speeds = speeds(dumps, first_frame, last_frame)
        block_size = BLOCK[scene]
        best = None
        for start in range(first_frame + 1, last_frame - block_size + 1):
            block = list(range(start, start + block_size))
            if not all(regular(frame_speeds, frame_index) for frame_index in block):
                continue
            composed = np.mean([frame_speeds[frame_index + 1] + frame_speeds[frame_index] for frame_index in block])
            score = abs(composed - TARGET_COMPOSED_MEDIAN[scene])
            if best is None or score < best[0]:
                best = (score, block, composed)
        if best is None:
            message = f"no regular block of {block_size} frames in scene {scene}"
            raise ValueError(message)
        chosen[scene] = {"frames": best[1], "composed_median": round(best[2], 1)}
    return chosen


def main() -> None:
    """CLI: picks the benchmark blocks from the dumps in FG_DATA, writes pairs.json to the current directory."""
    dumps = DumpDirectory(Path(os.environ.get("FG_DATA") or DEFAULT_DATA))
    chosen_pairs = choose(dumps)
    Path("pairs.json").write_text(json.dumps(chosen_pairs, indent=1))
    print(json.dumps(chosen_pairs))


if __name__ == "__main__":
    main()
