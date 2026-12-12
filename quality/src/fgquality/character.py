#!/usr/bin/env python3
"""Edge and ghost metrics for the frames at t = 1/3 and 2/3, next to the halo benchmark.

Region: truth-side depth/velocity edges dilated by 4 px, HUD masked (`metrics.regions`).
  ragged_dist   mean distance (px) from a generated edge pixel to the nearest true edge (lower is better)
  edge_ratio    generated edge pixels / true edge pixels (1 = same; above 1 = ragged or broken edges)
  ghost         gradient energy more than 3 px away from any true edge, relative to the true energy (lower is better)
  sharpness     generated gradient energy / true gradient energy (1 = same)
  flicker       |(G2-G1)-(T2-T1)| / |T2-T1|: how far the change between the two frames is from the true change

  uv run fg-character --bench target/release/fg-bench [--extra '--vignette 1.2'] [--json out.json]
"""

import argparse
import json
import os
import tempfile
from collections.abc import Sequence
from pathlib import Path
from typing import Any

import numpy as np
from numpy.typing import NDArray

from fgquality import quad
from fgquality.bench import DEFAULT_BENCH, BenchRunner
from fgquality.dumps import DEFAULT_DATA, DumpDirectory, load_pairs
from fgquality.imaging import box_any, luma_rec601, sobel
from fgquality.metrics import regions

EDGE = 0.08
RADIUS_MAX = 6


def distance_to(mask: NDArray[np.bool_]) -> NDArray[np.float32]:
    distance = np.full(mask.shape, RADIUS_MAX + 1, np.float32)
    distance[mask] = 0
    for radius in range(1, RADIUS_MAX + 1):
        reached = box_any(mask, radius)
        distance[reached & (distance > radius)] = radius
    return distance


def measure(
    truths: Sequence[NDArray[Any]], generated: Sequence[NDArray[Any]], region: NDArray[np.bool_]
) -> dict[str, float]:
    """Edge character of a generated frame against its truth inside `region`.

    Metrics: ragged_dist, edge_ratio, ghost, sharpness, flicker (dimensionless means over the pair; ragged_dist in
    pixels).
    """
    rows = {"ragged_dist": [], "edge_ratio": [], "ghost": [], "sharpness": []}
    for truth, image in zip(truths, generated, strict=False):
        generated_gradient = sobel(luma_rec601(image))
        truth_gradient = sobel(luma_rec601(truth))
        generated_edges = generated_gradient > EDGE
        truth_edges = truth_gradient > EDGE
        picked = generated_edges & region
        rows["ragged_dist"].append(float(distance_to(truth_edges)[picked].mean()) if picked.any() else np.nan)
        rows["edge_ratio"].append(float(picked.sum() / max((truth_edges & region).sum(), 1)))
        far = ~box_any(truth_edges, 3) & region
        energy = max(truth_gradient[region].sum(), 1e-6)
        rows["ghost"].append(float(np.maximum(generated_gradient - 0.04, 0)[far].sum() / energy))
        rows["sharpness"].append(float(generated_gradient[region].sum() / energy))
    result = {name: float(np.nanmean(values)) for name, values in rows.items()}
    change = np.abs((generated[1] - generated[0]) - (truths[1] - truths[0])).mean(-1)[region].mean()
    result["flicker"] = float(change / max(np.abs(truths[1] - truths[0]).mean(-1)[region].mean(), 1e-6))
    return result


def main() -> None:
    """CLI: measures edge character of generated frames from recorded dumps with fg-bench.

    Prints a table, optionally writes JSON.
    """
    parser = argparse.ArgumentParser()
    parser.add_argument("--bench", default=str(DEFAULT_BENCH))
    parser.add_argument("--per-scene", type=int, default=2)
    parser.add_argument("--extra", default="")
    parser.add_argument("--name", default="current")
    parser.add_argument("--json")
    arguments = parser.parse_args()
    dumps = DumpDirectory(Path(os.environ.get("FG_DATA") or DEFAULT_DATA))
    bench = BenchRunner(executable=Path(arguments.bench), extra=tuple(arguments.extra.split()))
    rows = {}
    with tempfile.TemporaryDirectory() as temporary_directory:
        for scene, start in quad.starts(load_pairs(), arguments.per_scene):
            triplets = [quad.quad_triplet(dumps, start, k) for k in (1, 2)]
            generated = [
                quad.generate(bench, dumps, start, triplet.velocity, k / 3, Path(temporary_directory)).astype(
                    np.float32
                )
                / 255.0
                for k, triplet in zip((1, 2), triplets, strict=True)
            ]
            truths = [triplet.truth for triplet in triplets]
            masks = regions(triplets[0])
            region = masks.near & masks.valid
            rows[f"{scene}-{start}"] = measure(truths, generated, region)
    names = ["ragged_dist", "edge_ratio", "ghost", "sharpness", "flicker"]
    print(arguments.name)
    print(f"  {'scene':<6}", *[f"{name:>11}" for name in names])
    for scene in dict.fromkeys(key.split("-")[0] for key in rows):
        picked = [row for key, row in rows.items() if key.startswith(scene)]
        print(f"  {scene:<6}", *[f"{np.mean([row[name] for row in picked]):11.3f}" for name in names])
    if arguments.json:
        Path(arguments.json).write_text(json.dumps(rows, indent=1))


if __name__ == "__main__":
    main()
