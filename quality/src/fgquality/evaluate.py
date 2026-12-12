#!/usr/bin/env python3
"""Halo benchmark for frame generators. See README.md.

  uv run fg-evaluate --builtin all
  uv run fg-evaluate --generator-cmd '/path/bench --previous {prev} --current {cur} --velocity {vel} \
      --presented {pres} --depth-previous {dprev} --depth-current {dcur} --output {out} \
      --t 0.5 --iterations 1' --name mine
  uv run fg-evaluate --generator-py my_proto.py:generate --name proto

Python API:  from fgquality.evaluate import evaluate; evaluate(fn, dumps, pairs, name="x")  with
  fn(prev_hudless, cur_hudless, vel, depth_prev, depth_cur, presented) -> HxWx3 uint8 RGB.
"""

import argparse
import itertools
import json
import multiprocessing as mp
import os
import subprocess
import sys
import tempfile
import time
from collections.abc import Callable
from pathlib import Path
from typing import Any, Literal, TypedDict

import numpy as np
from numpy.typing import NDArray
from PIL import Image

from fgquality import generators
from fgquality.domain import Triplet
from fgquality.dumps import DEFAULT_DATA, DEFAULT_PAIRS, DumpDirectory, load_pairs
from fgquality.metrics import frame_metrics, regions, temporal_term, triplet_at

METRICS = [
    "tol_band",
    "tol_all",
    "tol_near",
    "invented",
    "lost",
    "halo_area",
    "halo_area_near",
    "mae",
    "band_mae",
    "near_mae",
    "off_mae",
    "bad",
    "band_bad",
    "ghost",
    "smear",
    "band_frac",
]


def command_generator(template: str, dumps: DumpDirectory) -> Callable[[Triplet], NDArray[np.uint8]]:
    """Wrap a shell template ({prev} {cur} {vel} {pres} {dprev} {dcur} {out}) into a generator.

    The generator operates on the ORIGINAL dump files plus a temp float16 velocity file.
    Output: RGBA8 raw of the dump frame size.
    """

    def run(triplet: Triplet) -> NDArray[np.uint8]:
        frame_index = triplet.frame_index
        with tempfile.TemporaryDirectory() as temporary_directory:
            velocity_path, output_path = Path(temporary_directory) / "vel.raw", Path(temporary_directory) / "out.raw"
            triplet.velocity.astype(np.float16).tofile(velocity_path)
            command = template.format(
                prev=dumps.path(frame_index - 1, "copy_hudless"),
                cur=dumps.path(frame_index + 1, "copy_hudless"),
                vel=velocity_path,
                pres=dumps.path(frame_index + 1, "swapchain"),
                dprev=dumps.path(frame_index - 1, "copy_depth"),
                dcur=dumps.path(frame_index + 1, "copy_depth"),
                out=output_path,
            )
            result = subprocess.run(command, shell=True, capture_output=True, text=True, check=False)
            if result.returncode != 0 or not output_path.exists():
                msg = f"generator command failed: {command}\n{result.stderr[-500:]}"
                raise RuntimeError(msg)
            return np.fromfile(output_path, np.uint8).reshape(dumps.height, dumps.width, 4)[..., :3]

    return run


class _WorkerState(TypedDict, total=False):
    kind: Literal["py", "cmd"]
    generator: Callable[..., Any]
    velocity: Literal["composed", "naive"]
    save_directory: str | None
    dumps: DumpDirectory


# Pool workers are forked and cannot receive per-call arguments through pool.map, so they read module state.
_STATE: _WorkerState = {}


def _work(frame_index: int) -> tuple[int, dict[str, float], NDArray[np.float16], NDArray[np.bool_]]:
    dumps = _STATE["dumps"]
    triplet = triplet_at(dumps, frame_index)
    if _STATE["kind"] == "cmd":
        generated = _STATE["generator"](triplet)
    else:
        velocity = triplet.naive_velocity if _STATE["velocity"] == "naive" else triplet.velocity
        generated = _STATE["generator"](
            triplet.previous,
            triplet.current,
            velocity,
            triplet.depth_previous,
            triplet.depth_current,
            triplet.presented,
        )
    generated = np.asarray(generated)[..., :3]
    if generated.shape != (dumps.height, dumps.width, 3) or generated.dtype != np.uint8:
        msg = "generator must return HxWx3 uint8"
        raise ValueError(msg)
    frame_regions = regions(triplet)
    metrics, error = frame_metrics(triplet, generated, frame_regions)
    save_directory = _STATE.get("save_directory")
    if save_directory is not None:
        Image.fromarray(generated).save(Path(save_directory) / f"gen_{frame_index:06d}.png")
    return frame_index, metrics, error, frame_regions.band & frame_regions.valid


def evaluate(
    generator: Callable[..., Any] | tuple[str, str],
    dumps: DumpDirectory,
    pairs: dict[str, list[int]],
    *,
    name: str = "generator",
    workers: int | None = None,
    velocity: Literal["composed", "naive"] = "composed",
    save_dir: str | None = None,
) -> dict[str, Any]:
    """generator: python callable, or ('cmd', template). Returns result dict (see README)."""
    kind: Literal["py", "cmd"] = "py"
    if isinstance(generator, tuple):
        kind, generator = "cmd", command_generator(generator[1], dumps)
    _STATE.update(kind=kind, generator=generator, velocity=velocity, save_directory=save_dir, dumps=dumps)
    if save_dir is not None:
        Path(save_dir).mkdir(parents=True, exist_ok=True)
    frames = [frame_index for scene_frames in pairs.values() for frame_index in scene_frames]
    workers = workers or min(len(frames), os.cpu_count() or 1, 8)
    started = time.time()
    if workers > 1:
        with mp.get_context("fork").Pool(workers) as pool:
            results = pool.map(_work, frames, chunksize=1)
    else:
        results = [_work(frame_index) for frame_index in frames]
    by_frame = {frame_index: (metrics, error, mask) for frame_index, metrics, error, mask in results}
    out = {
        "name": name,
        "vel": velocity,
        "seconds": round(time.time() - started, 1),
        "frames": {},
        "scenes": {},
        "temporal": {},
    }
    for scene, scene_frames in pairs.items():
        for frame_index in scene_frames:
            out["frames"][frame_index] = by_frame[frame_index][0]
        flicker_values = []
        for first, second in itertools.pairwise(scene_frames):
            if second == first + 1:
                mask = by_frame[first][2] & by_frame[second][2]
                flicker_values.append(temporal_term(by_frame[first][1], by_frame[second][1], mask))
        out["temporal"][scene] = float(np.mean(flicker_values)) if flicker_values else float("nan")
        rows = [by_frame[frame_index][0] for frame_index in scene_frames]
        out["scenes"][scene] = {key: float(np.nanmean([row[key] for row in rows])) for key in METRICS}
        out["scenes"][scene]["flicker"] = out["temporal"][scene]
    all_rows = [by_frame[frame_index][0] for scene_frames in pairs.values() for frame_index in scene_frames]
    out["overall"] = {key: float(np.nanmean([row[key] for row in all_rows])) for key in METRICS}
    out["overall"]["flicker"] = float(np.nanmean(list(out["temporal"].values())))
    out["overall"]["halo_score"] = halo_score(out["overall"])
    for scene in out["scenes"]:
        out["scenes"][scene]["halo_score"] = halo_score(out["scenes"][scene])
    return out


def halo_score(metrics: dict[str, float]) -> float:
    """Headline, lower is better: % of silhouette-band pixels that stay wrong after allowing +-2 px shifts."""
    return 100.0 * metrics["halo_area"]


def compare(result: dict[str, Any], baseline: dict[str, Any], metric: str = "tol_band") -> dict[str, float | int]:
    """Paired per-frame comparison vs a baseline result: mean delta, relative delta, win rate (lower metric wins)."""
    deltas = np.array(
        [result["frames"][frame][metric] - baseline["frames"][frame][metric] for frame in baseline["frames"]]
    )
    base = np.mean([baseline["frames"][frame][metric] for frame in baseline["frames"]])
    return {
        "delta": float(deltas.mean()),
        "rel": float(deltas.mean() / base),
        "stderr": float(deltas.std(ddof=1) / np.sqrt(len(deltas))),
        "wins": int((deltas < 0).sum()),
        "n": len(deltas),
    }


def table(results: list[dict[str, Any]], *, scene_detail: bool = True) -> str:
    columns = ["halo_score", "tol_band", "invented", "lost", "ghost", "smear", "flicker", "band_mae", "mae"]
    lines = [f"{'generator':<16}" + "".join(f"{column:>11}" for column in columns)]
    lines.extend(
        f"{result['name'][:16]:<16}" + "".join(f"{result['overall'][column]:11.4f}" for column in columns)
        for result in results
    )
    if scene_detail:
        for scene in results[0]["scenes"]:
            lines.append(f"-- scene {scene}")
            lines.extend(
                f"{result['name'][:16]:<16}" + "".join(f"{result['scenes'][scene][column]:11.4f}" for column in columns)
                for result in results
            )
    return "\n".join(lines)


def main() -> None:
    """CLI: scores generators on the regression pairs.

    Prints a metrics table with paired comparison to the first generator, optionally writes JSON.
    """
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument(
        "--generator-cmd",
        action="append",
        default=[],
        help="shell template with {prev} {cur} {vel} {pres} {dprev} {dcur} {out}",
    )
    parser.add_argument("--generator-py", action="append", default=[], help="file.py:function")
    parser.add_argument("--builtin", default="", help="comma list of builtin names, or 'all'")
    parser.add_argument(
        "--name", action="append", default=[], help="label for each --generator-cmd/--generator-py (in order)"
    )
    parser.add_argument("--scenes", default=None, help="comma list: turn,ride,run")
    parser.add_argument("--vel", choices=["composed", "naive"], default="composed")
    parser.add_argument("--workers", type=int, default=None)
    parser.add_argument("--save-dir", default=None, help="write generated PNGs here (per generator subfolder)")
    parser.add_argument("--json", default=None)
    arguments = parser.parse_args()
    dumps = DumpDirectory(Path(os.environ.get("FG_DATA") or DEFAULT_DATA))
    pairs = load_pairs(
        Path(os.environ.get("FG_PAIRS") or DEFAULT_PAIRS), arguments.scenes.split(",") if arguments.scenes else None
    )
    names = list(arguments.name)
    jobs: list[tuple[str, Any]] = [
        (names.pop(0) if names else "cmd", ("cmd", template)) for template in arguments.generator_cmd
    ]
    for spec in arguments.generator_py:
        file, function = spec.rsplit(":", 1)
        sys.path.insert(0, str(Path(file).resolve().parent))
        module = __import__(Path(file).stem)
        jobs.append((names.pop(0) if names else function, getattr(module, function)))
    if arguments.builtin:
        wanted = list(generators.GENERATORS) if arguments.builtin == "all" else arguments.builtin.split(",")
        jobs.extend((builtin_name, generators.GENERATORS[builtin_name]) for builtin_name in wanted)
    results = []
    for name, generator in jobs:
        save_directory = str(Path(arguments.save_dir) / name) if arguments.save_dir else None
        result = evaluate(
            generator,
            dumps,
            pairs,
            name=name,
            workers=arguments.workers,
            velocity=arguments.vel,
            save_dir=save_directory,
        )
        results.append(result)
        print("{} done in {:.1f}s".format(name, result["seconds"]), file=sys.stderr)
    print(table(results))
    if len(results) > 1:
        print(
            "\npaired vs first ({}): metric tol_band  (rel delta, wins/frames; negative = better)".format(
                results[0]["name"]
            )
        )
        for result in results[1:]:
            comparison = compare(result, results[0])
            stderr = 100 * comparison["stderr"] / max(results[0]["overall"]["tol_band"], 1e-9)
            print(
                f"{result['name'][:16]:<16} {100 * comparison['rel']:+6.1f}% +-{stderr:.1f}%"
                f"  wins {comparison['wins']}/{comparison['n']}"
            )
    if arguments.json:
        Path(arguments.json).write_text(json.dumps(results, indent=1))


if __name__ == "__main__":
    main()
