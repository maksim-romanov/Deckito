#!/usr/bin/env python3
"""Edge and ghost metrics for the frames at t = 1/3 and 2/3, next to the halo benchmark.

Region: truth-side depth/velocity edges dilated by 4 px, HUD masked (`fgmetric.regions`).
  ragged_dist   mean distance (px) from a generated edge pixel to the nearest true edge (lower is better)
  edge_ratio    generated edge pixels / true edge pixels (1 = same; above 1 = ragged or broken edges)
  ghost         gradient energy more than 3 px away from any true edge, relative to the true energy (lower is better)
  sharpness     generated gradient energy / true gradient energy (1 = same)
  flicker       |(G2-G1)-(T2-T1)| / |T2-T1|: how far the change between the two frames is from the true change

  python3 character.py --bench ../target/release/fg-bench [--extra '--vignette 1.2'] [--json out.json]
"""

import argparse
import json
import os
import sys
import tempfile
from pathlib import Path

import numpy as np

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import fgmetric as fm
import quad

EDGE = 0.08
RADIUS_MAX = 6


def distance_to(mask):
    distance = np.full(mask.shape, RADIUS_MAX + 1, np.float32)
    distance[mask] = 0
    for radius in range(1, RADIUS_MAX + 1):
        reached = fm.box_any(mask, radius)
        distance[reached & (distance > radius)] = radius
    return distance


def measure(truths, generated, region):
    rows = {"ragged_dist": [], "edge_ratio": [], "ghost": [], "sharpness": []}
    for truth, image in zip(truths, generated, strict=False):
        generated_gradient = fm.sobel(fm.luma(image))
        truth_gradient = fm.sobel(fm.luma(truth))
        generated_edges = generated_gradient > EDGE
        truth_edges = truth_gradient > EDGE
        picked = generated_edges & region
        rows["ragged_dist"].append(float(distance_to(truth_edges)[picked].mean()) if picked.any() else np.nan)
        rows["edge_ratio"].append(float(picked.sum() / max((truth_edges & region).sum(), 1)))
        far = ~fm.box_any(truth_edges, 3) & region
        energy = max(truth_gradient[region].sum(), 1e-6)
        rows["ghost"].append(float(np.maximum(generated_gradient - 0.04, 0)[far].sum() / energy))
        rows["sharpness"].append(float(generated_gradient[region].sum() / energy))
    result = {name: float(np.nanmean(values)) for name, values in rows.items()}
    change = np.abs((generated[1] - generated[0]) - (truths[1] - truths[0])).mean(-1)[region].mean()
    result["flicker"] = float(change / max(np.abs(truths[1] - truths[0]).mean(-1)[region].mean(), 1e-6))
    return result


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--bench", default=os.path.join(quad.HERE, "..", "target", "release", "fg-bench"))
    parser.add_argument("--per-scene", type=int, default=2)
    parser.add_argument("--extra", default="")
    parser.add_argument("--name", default="current")
    parser.add_argument("--json")
    args = parser.parse_args()
    quad.EXTRA.extend(args.extra.split())
    rows = {}
    with tempfile.TemporaryDirectory() as directory:
        for scene, start in quad.starts(args.per_scene):
            generated = [
                quad.generate(args.bench, start, k, k / 3, directory).astype(np.float32) / 255.0 for k in (1, 2)
            ]
            truths = [fm.triple(quad.encode(start, k))["truth"] for k in (1, 2)]
            masks = fm.regions(quad.encode(start, 1))
            region = masks["near"] & masks["valid"]
            rows[f"{scene}-{start}"] = measure(truths, generated, region)
    names = ["ragged_dist", "edge_ratio", "ghost", "sharpness", "flicker"]
    print(args.name)
    print(f"  {'scene':<6}", *[f"{name:>11}" for name in names])
    for scene in dict.fromkeys(key.split("-")[0] for key in rows):
        picked = [row for key, row in rows.items() if key.startswith(scene)]
        print(f"  {scene:<6}", *[f"{np.mean([row[name] for row in picked]):11.3f}" for name in names])
    if args.json:
        Path(args.json).write_text(json.dumps(rows, indent=1))


if __name__ == "__main__":
    main()
