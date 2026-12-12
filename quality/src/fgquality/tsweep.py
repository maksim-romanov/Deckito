"""Temporal-coherence check of one generator across t, without ground truth.

For consecutive real frames (P, P+1) it renders t = k/16 and reports, outside the HUD:
  edge_previous  mean |G(1/32) - P|   (should be ~0: generated frames must hand over to the real ones)
  edge_current   mean |G(31/32) - P+1|
  pop            share of pixels whose distance to P shrinks by more than 0.02 as t grows (monotonicity broken)
  jump           share of pixels that change by more than 0.25 between two neighbouring t
Usage: uv run fg-tsweep [--bench PATH] [--pairs 2] [--json out.json]
"""

import argparse
import json
import os
import tempfile
from pathlib import Path
from typing import Any

import numpy as np
from numpy.typing import NDArray

from fgquality.bench import DEFAULT_BENCH, BenchRunner, bench_input
from fgquality.dumps import DEFAULT_DATA, DumpDirectory, load_pairs
from fgquality.imaging import luma_rec709

STEPS = 16
HUD_DIFFERENCE_THRESHOLD = 0.06
POP_THRESHOLD = 0.02
JUMP_THRESHOLD = 0.25


def render(
    bench: BenchRunner, dumps: DumpDirectory, previous: int, current: int, t: float, output: Path
) -> NDArray[Any]:
    """Runs fg-bench for the pair at moment `t` and returns the generated frame as float RGB.

    Raises CalledProcessError if fg-bench fails.
    """
    files = bench_input(dumps, previous, current, dumps.path(current, "copy_velocity"))
    return bench.run(files, output=output, t=t).astype(np.float32) / 255.0


def sweep(bench: BenchRunner, dumps: DumpDirectory, previous: int, current: int) -> dict[str, float]:
    """Sweeps the generated-frame moment across the pair; returns edge-match, pop and jump scores outside the HUD.

    Scores are fractions or mean absolute differences, 0 to 1.
    """
    previous_dump, current_dump = dumps.frame(previous), dumps.frame(current)
    previous_hudless = np.clip(previous_dump.hudless, 0, 1)
    current_hudless = np.clip(current_dump.hudless, 0, 1)
    presented = current_dump.swapchain.astype(np.float32) / 255.0
    keep = np.abs(presented - current_hudless).max(-1) <= HUD_DIFFERENCE_THRESHOLD
    with tempfile.TemporaryDirectory() as directory:
        output = Path(directory) / "g.raw"
        times = [1 / 32] + [k / STEPS for k in range(1, STEPS)] + [31 / 32]
        frames = [render(bench, dumps, previous, current, t, output) for t in times]

    distance = [np.abs(luma_rec709(frame) - luma_rec709(previous_hudless)) for frame in frames]
    return {
        "edge_previous": float(np.abs(frames[0] - previous_hudless)[keep].mean()),
        "edge_current": float(np.abs(frames[-1] - current_hudless)[keep].mean()),
        "pop": float(
            np.mean([((distance[k + 1] < distance[k] - POP_THRESHOLD)[keep]).mean() for k in range(1, len(frames) - 2)])
        ),
        "jump": float(
            np.mean(
                [
                    ((np.abs(frames[k + 1] - frames[k]).max(-1) > JUMP_THRESHOLD)[keep]).mean()
                    for k in range(1, len(frames) - 2)
                ]
            )
        ),
    }


def main() -> None:
    """CLI: runs the moment sweep over the recorded pairs in pairs.json.

    Prints the scores per scene, optionally writes JSON.
    """
    parser = argparse.ArgumentParser()
    parser.add_argument("--bench", default=str(DEFAULT_BENCH))
    parser.add_argument("--pairs", type=int, default=2, help="pairs per scene")
    parser.add_argument("--json")
    arguments = parser.parse_args()
    dumps = DumpDirectory(Path(os.environ.get("FG_DATA") or DEFAULT_DATA))
    bench = BenchRunner(executable=Path(arguments.bench))
    rows = {}
    for scene, frames in load_pairs().items():
        for index in range(arguments.pairs):
            key = f"{scene}-{frames[index]}"
            rows[key] = sweep(bench, dumps, frames[index], frames[index + 1])
            print(key, " ".join(f"{name}={value:.4f}" for name, value in rows[key].items()))
    mean = {name: float(np.mean([row[name] for row in rows.values()])) for name in next(iter(rows.values()))}
    print("mean", " ".join(f"{name}={value:.4f}" for name, value in mean.items()))
    if arguments.json:
        Path(arguments.json).write_text(json.dumps({"pairs": rows, "mean": mean}, indent=1))


if __name__ == "__main__":
    main()
