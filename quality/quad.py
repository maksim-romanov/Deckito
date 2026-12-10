#!/usr/bin/env python3
"""Ground-truth benchmark for the frames between real frames Q and Q+3 (t = 1/3 and 2/3).

The generator gets prev=Q, cur=Q+3 and the game's velocity chained over three frames; the real
frames Q+1 and Q+2 are the truth. Chaining three steps and the larger gap make the numbers
pessimistic: use them to rank variants, not as what the player sees.

  python3 quad.py --bench ../target/release/fg-bench [--name x] [--json out.json]
"""

import argparse
import json
import os
import subprocess
import sys
import tempfile
from pathlib import Path

import numpy as np

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import fgmetric as fm

HERE = os.path.dirname(os.path.abspath(__file__))
OFFSET = 100_000_000
_original_triple = fm.triple


def encode(q, k):
    return OFFSET + q * 10 + k


def quad_triple(q, k):
    a, c = fm.load(q), fm.load(q + 3)
    middle = fm.load(q + 2), fm.load(q + 1)
    flow, valid = fm.compose_velocity(c["vel"], c["depth"], middle[0]["vel"], middle[0]["depth"])
    flow, valid2 = fm.compose_velocity(flow, c["depth"], middle[1]["vel"], middle[1]["depth"], fallback_scale=1.5)
    truth = fm.load(q + k)
    return dict(
        p=encode(q, k),
        prev=a["hudless"],
        cur=c["hudless"],
        vel=flow,
        depth_prev=a["depth"],
        depth_cur=c["depth"],
        presented=c["swap"],
        truth=np.clip(truth["hudless"], 0, 1),
        truth_swap=truth["swap"],
        truth_depth=truth["depth"],
        truth_vel=truth["vel"],
        composed_valid=valid & valid2,
    )


def triple(p):
    if p >= OFFSET:
        q, k = divmod(p - OFFSET, 10)
        return quad_triple(q, k)
    return _original_triple(p)


fm.triple = __import__("functools").lru_cache(maxsize=12)(triple)


EXTRA = []


def generate(bench, q, k, t, tmp, ts_arg=None):
    data = fm.triple(encode(q, k))
    velocity, out = os.path.join(tmp, "vel.raw"), os.path.join(tmp, "out.raw")
    data["vel"].astype(np.float16).tofile(velocity)
    command = [
        bench,
        "--previous",
        fm.path(q, "copy_hudless"),
        "--current",
        fm.path(q + 3, "copy_hudless"),
        "--velocity",
        velocity,
        "--presented",
        fm.path(q + 3, "swapchain"),
        "--depth-previous",
        fm.path(q, "copy_depth"),
        "--depth-current",
        fm.path(q + 3, "copy_depth"),
        "--output",
        out,
        "--t",
        repr(t),
        "--iterations",
        "1",
        *EXTRA,
    ]
    subprocess.run(command, check=True, capture_output=True)
    return np.fromfile(out, np.uint8).reshape(fm.H, fm.W, 4)[..., :3]


def starts(per_scene):
    pairs = json.loads(Path(os.path.join(HERE, "pairs.json")).read_text())
    return [(scene, info["frames"][2 * i]) for scene, info in pairs.items() for i in range(per_scene)]


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--bench", default=os.path.join(HERE, "..", "target", "release", "fg-bench"))
    ap.add_argument("--per-scene", type=int, default=2)
    ap.add_argument("--name", default="current")
    ap.add_argument("--json")
    ap.add_argument("--extra", default="", help="extra fg-bench arguments, e.g. '--vignette 1.1'")
    args = ap.parse_args()
    EXTRA.extend(args.extra.split())
    rows = {}
    with tempfile.TemporaryDirectory() as tmp:
        for scene, q in starts(args.per_scene):
            for k, t in ((1, 1 / 3), (2, 2 / 3)):
                image = generate(args.bench, q, k, t, tmp)
                metrics, _ = fm.frame_metrics(encode(q, k), image)
                rows[f"{scene}-{q}-t{k}"] = metrics
    summary = {}
    for k in (1, 2):
        picked = [row for key, row in rows.items() if key.endswith(f"t{k}")]
        summary[f"t{k}/3"] = {
            name: float(np.nanmean([row[name] for row in picked]))
            for name in ("halo_area", "tol_band", "invented", "lost", "ghost", "smear", "mae", "band_mae")
        }
        summary[f"t{k}/3"]["halo_score"] = 100 * summary[f"t{k}/3"]["halo_area"]
    print(args.name)
    for label, row in summary.items():
        print(
            f"  {label}: "
            + " ".join(
                f"{name}={row[name]:.4f}"
                for name in ("halo_score", "tol_band", "invented", "lost", "ghost", "smear", "mae")
            )
        )
    if args.json:
        Path(args.json).write_text(json.dumps({"summary": summary, "frames": rows}, indent=1))


if __name__ == "__main__":
    main()
