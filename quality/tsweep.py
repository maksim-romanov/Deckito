"""Temporal-coherence check of one generator across t, without ground truth.

For consecutive real frames (P, P+1) it renders t = k/16 and reports, outside the HUD:
  edge_previous  mean |G(1/32) - P|   (should be ~0: generated frames must hand over to the real ones)
  edge_current   mean |G(31/32) - P+1|
  pop            share of pixels whose distance to P shrinks by more than 0.02 as t grows (monotonicity broken)
  jump           share of pixels that change by more than 0.25 between two neighbouring t
Usage: python3 tsweep.py [--bench PATH] [--pairs 2] [--json out.json]
"""

import argparse
import json
import os
import subprocess
import sys
import tempfile
from pathlib import Path

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import fgmetric as fm
import numpy as np

STEPS = 16


def render(bench, previous, current, t, out):
    def p(n, kind):
        return fm.path(n, kind)

    subprocess.run(
        [
            bench,
            "--previous",
            p(previous, "copy_hudless"),
            "--current",
            p(current, "copy_hudless"),
            "--velocity",
            p(current, "copy_velocity"),
            "--presented",
            p(current, "swapchain"),
            "--depth-previous",
            p(previous, "copy_depth"),
            "--depth-current",
            p(current, "copy_depth"),
            "--output",
            out,
            "--t",
            repr(t),
            "--iterations",
            "1",
        ],
        check=True,
        capture_output=True,
    )
    return np.fromfile(out, np.uint8).reshape(fm.H, fm.W, 4)[..., :3].astype(np.float32) / 255.0


def sweep(bench, previous, current):
    a, b = fm.load(previous), fm.load(current)
    prev_u8 = np.clip(a["hudless"], 0, 1)
    cur_u8 = np.clip(b["hudless"], 0, 1)
    presented = b["swap"].astype(np.float32) / 255.0
    keep = np.abs(presented - cur_u8).max(-1) <= 0.06
    with tempfile.TemporaryDirectory() as directory:
        out = os.path.join(directory, "g.raw")
        times = [1 / 32] + [k / STEPS for k in range(1, STEPS)] + [31 / 32]
        frames = [render(bench, previous, current, t, out) for t in times]

    def luma(x):
        return x @ np.array([0.2126, 0.7152, 0.0722], np.float32)

    distance = [np.abs(luma(g) - luma(prev_u8)) for g in frames]
    result = {
        "edge_previous": float(np.abs(frames[0] - prev_u8)[keep].mean()),
        "edge_current": float(np.abs(frames[-1] - cur_u8)[keep].mean()),
        "pop": float(
            np.mean([((distance[k + 1] < distance[k] - 0.02)[keep]).mean() for k in range(1, len(frames) - 2)])
        ),
        "jump": float(
            np.mean(
                [((np.abs(frames[k + 1] - frames[k]).max(-1) > 0.25)[keep]).mean() for k in range(1, len(frames) - 2)]
            )
        ),
    }
    return result


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument(
        "--bench",
        default=os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "target", "release", "fg-bench"),
    )
    ap.add_argument("--pairs", type=int, default=2, help="pairs per scene")
    ap.add_argument("--json")
    args = ap.parse_args()
    pairs = json.loads(Path(os.path.join(os.path.dirname(os.path.abspath(__file__)), "pairs.json")).read_text())
    rows = {}
    for scene, info in pairs.items():
        frames = info["frames"]
        for index in range(args.pairs):
            key = f"{scene}-{frames[index]}"
            rows[key] = sweep(args.bench, frames[index], frames[index + 1])
            print(key, " ".join(f"{name}={value:.4f}" for name, value in rows[key].items()))
    mean = {name: float(np.mean([row[name] for row in rows.values()])) for name in next(iter(rows.values()))}
    print("mean", " ".join(f"{name}={value:.4f}" for name, value in mean.items()))
    if args.json:
        Path(args.json).write_text(json.dumps({"pairs": rows, "mean": mean}, indent=1))


if __name__ == "__main__":
    main()
