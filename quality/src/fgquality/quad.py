#!/usr/bin/env python3
"""Ground-truth benchmark for the frames between real frames Q and Q+3 (t = 1/3 and 2/3).

The generator gets previous=Q, current=Q+3 and the game's velocity chained over three frames; the real
frames Q+1 and Q+2 are the truth. Chaining three steps and the larger gap make the numbers
pessimistic: use them to rank variants, not as what the player sees.

  uv run fg-quad --bench target/release/fg-bench [--name x] [--json out.json]
"""

import argparse
import json
import os
import tempfile
from collections.abc import Mapping, Sequence
from pathlib import Path

import numpy as np
from numpy.typing import NDArray

from fgquality.bench import DEFAULT_BENCH, BenchRunner, bench_input
from fgquality.domain import FrameSource, Triplet
from fgquality.dumps import DEFAULT_DATA, DumpDirectory, load_pairs
from fgquality.metrics import compose_velocity, frame_metrics

QUAD_SPAN = 3
SECOND_HOP_FALLBACK_SCALE = 1.5


def quad_triplet(source: FrameSource, start: int, step: int) -> Triplet:
    """Builds a triplet from four consecutive real frames starting at `start`.

    Ground truth is at `start + step`; velocity is composed across both gaps.
    """
    first, last = source.frame(start), source.frame(start + QUAD_SPAN)
    middle = source.frame(start + 2), source.frame(start + 1)
    flow, valid = compose_velocity(last.velocity, last.depth, middle[0].velocity, middle[0].depth)
    flow, valid_second = compose_velocity(
        flow, last.depth, middle[1].velocity, middle[1].depth, fallback_scale=SECOND_HOP_FALLBACK_SCALE
    )
    truth = source.frame(start + step)
    return Triplet(
        frame_index=start + step,
        previous=first.hudless,
        current=last.hudless,
        velocity=flow,
        depth_previous=first.depth,
        depth_current=last.depth,
        presented=last.swapchain,
        truth=np.clip(truth.hudless, 0, 1),
        truth_swapchain=truth.swapchain,
        truth_depth=truth.depth,
        truth_velocity=truth.velocity,
        composed_valid=valid & valid_second,
        naive_velocity=2.0 * last.velocity,
    )


def generate(
    bench: BenchRunner, dumps: DumpDirectory, start: int, velocity: NDArray[np.float32], t: float, directory: Path
) -> NDArray[np.uint8]:
    """Runs fg-bench between frames `start` and `start + 3` with `velocity`; returns the frame at moment `t`.

    Raises CalledProcessError if fg-bench fails.
    """
    velocity_path = directory / "vel.raw"
    velocity.astype(np.float16).tofile(velocity_path)
    files = bench_input(dumps, start, start + QUAD_SPAN, velocity_path)
    return bench.run(files, output=directory / "out.raw", t=t)


def starts(pairs: Mapping[str, Sequence[int]], per_scene: int) -> list[tuple[str, int]]:
    """The first frame of each four-frame group: every other frame of each scene, `per_scene` groups per scene."""
    return [(scene, frames[2 * i]) for scene, frames in pairs.items() for i in range(per_scene)]


def main() -> None:
    """CLI: scores fg-bench output against ground truth on four-frame triplets.

    Prints per-scene metrics, optionally writes JSON.
    """
    parser = argparse.ArgumentParser()
    parser.add_argument("--bench", default=str(DEFAULT_BENCH))
    parser.add_argument("--per-scene", type=int, default=2)
    parser.add_argument("--name", default="current")
    parser.add_argument("--json")
    parser.add_argument("--extra", default="", help="extra fg-bench arguments, e.g. '--vignette 1.1'")
    arguments = parser.parse_args()
    dumps = DumpDirectory(Path(os.environ.get("FG_DATA") or DEFAULT_DATA))
    bench = BenchRunner(executable=Path(arguments.bench), extra=tuple(arguments.extra.split()))
    rows = {}
    with tempfile.TemporaryDirectory() as temporary_directory:
        for scene, start in starts(load_pairs(), arguments.per_scene):
            for k, t in ((1, 1 / 3), (2, 2 / 3)):
                triplet = quad_triplet(dumps, start, k)
                image = generate(bench, dumps, start, triplet.velocity, t, Path(temporary_directory))
                metrics, _ = frame_metrics(triplet, image)
                rows[f"{scene}-{start}-t{k}"] = metrics
    summary = {}
    for k in (1, 2):
        picked = [row for key, row in rows.items() if key.endswith(f"t{k}")]
        summary[f"t{k}/3"] = {
            name: float(np.nanmean([row[name] for row in picked]))
            for name in ("halo_area", "tol_band", "invented", "lost", "ghost", "smear", "mae", "band_mae")
        }
        summary[f"t{k}/3"]["halo_score"] = 100 * summary[f"t{k}/3"]["halo_area"]
    print(arguments.name)
    for label, row in summary.items():
        print(
            f"  {label}: "
            + " ".join(
                f"{name}={row[name]:.4f}"
                for name in ("halo_score", "tol_band", "invented", "lost", "ghost", "smear", "mae")
            )
        )
    if arguments.json:
        Path(arguments.json).write_text(json.dumps({"summary": summary, "frames": rows}, indent=1))


if __name__ == "__main__":
    main()
