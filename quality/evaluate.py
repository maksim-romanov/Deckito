#!/usr/bin/env python3
"""Halo benchmark for frame generators. See README.md.

  python3 evaluate.py --builtin all
  python3 evaluate.py --generator-cmd '/path/bench --previous {prev} --current {cur} --velocity {vel} \
      --presented {pres} --depth-previous {dprev} --depth-current {dcur} --output {out} \
      --t 0.5 --iterations 1' --name mine
  python3 evaluate.py --generator-py my_proto.py:generate --name proto

Python API:  from evaluate import evaluate; evaluate(fn, name="x")  with
  fn(prev_hudless, cur_hudless, vel, depth_prev, depth_cur, presented) -> HxWx3 uint8 RGB.
"""

import argparse
import json
import multiprocessing as mp
import os
import subprocess
import sys
import tempfile
import time
from pathlib import Path

import numpy as np

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import fgmetric as fm

HERE = os.path.dirname(os.path.abspath(__file__))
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


def default_pairs(scenes=None):
    pairs = json.loads(Path(os.environ.get("FG_PAIRS") or os.path.join(HERE, "pairs.json")).read_text())
    return {s: v["frames"] for s, v in pairs.items() if scenes is None or s in scenes}


def command_generator(template):
    """Wrap a shell template ({prev} {cur} {vel} {pres} {dprev} {dcur} {out}) into a generator that
    operates on the ORIGINAL dump files plus a temp float16 velocity file. Output: 1280x800 RGBA8 raw."""

    def run(triple_data):
        p = triple_data["p"]
        with tempfile.TemporaryDirectory() as tmp:
            vel_path, out_path = os.path.join(tmp, "vel.raw"), os.path.join(tmp, "out.raw")
            triple_data["vel"].astype(np.float16).tofile(vel_path)
            cmd = template.format(
                prev=fm.path(p - 1, "copy_hudless"),
                cur=fm.path(p + 1, "copy_hudless"),
                vel=vel_path,
                pres=fm.path(p + 1, "swapchain"),
                dprev=fm.path(p - 1, "copy_depth"),
                dcur=fm.path(p + 1, "copy_depth"),
                out=out_path,
            )
            res = subprocess.run(cmd, shell=True, capture_output=True, text=True)
            if res.returncode != 0 or not os.path.exists(out_path):
                raise RuntimeError(f"generator command failed: {cmd}\n{res.stderr[-500:]}")
            return np.fromfile(out_path, np.uint8).reshape(fm.H, fm.W, 4)[..., :3]

    return run


_STATE = {}


def _work(p):
    t = fm.triple(p)
    if _STATE["kind"] == "cmd":
        img = _STATE["fn"](t)
    else:
        vel = t["naive_vel"] if _STATE["vel"] == "naive" else t["vel"]
        img = _STATE["fn"](t["prev"], t["cur"], vel, t["depth_prev"], t["depth_cur"], t["presented"])
    img = np.asarray(img)[..., :3]
    assert img.shape == (fm.H, fm.W, 3) and img.dtype == np.uint8, "generator must return HxWx3 uint8"
    metrics, err = fm.frame_metrics(p, img)
    if _STATE.get("save"):
        from PIL import Image

        Image.fromarray(img).save(os.path.join(_STATE["save"], f"gen_{p:06d}.png"))
    mask = fm.regions(p)["band"] & fm.regions(p)["valid"]
    return p, metrics, err, mask


def evaluate(generator, name="generator", pairs=None, workers=None, vel="composed", save_dir=None, quiet=False):
    """generator: python callable, or ('cmd', template). Returns result dict (see README)."""
    pairs = pairs or default_pairs()
    kind = "py"
    if isinstance(generator, tuple):
        kind, generator = "cmd", command_generator(generator[1])
    _STATE.update(kind=kind, fn=generator, vel=vel, save=save_dir)
    if save_dir:
        os.makedirs(save_dir, exist_ok=True)
    frames = [p for s in pairs.values() for p in s]
    workers = workers or min(len(frames), os.cpu_count() or 1, 8)
    t0 = time.time()
    if workers > 1:
        with mp.get_context("fork").Pool(workers) as pool:
            results = pool.map(_work, frames, chunksize=1)
    else:
        results = [_work(p) for p in frames]
    by_p = {p: (m, e, k) for p, m, e, k in results}
    out = dict(name=name, vel=vel, seconds=round(time.time() - t0, 1), frames={}, scenes={}, temporal={})
    for scene, plist in pairs.items():
        for p in plist:
            out["frames"][p] = by_p[p][0]
        flick = []
        for a, b in zip(plist, plist[1:], strict=False):
            if b == a + 1:
                d = np.abs(by_p[b][1].astype(np.float32) - by_p[a][1].astype(np.float32)).mean(-1)
                m = by_p[a][2] & by_p[b][2]
                flick.append(float(d[m].mean()))
        out["temporal"][scene] = float(np.mean(flick)) if flick else float("nan")
        rows = [by_p[p][0] for p in plist]
        out["scenes"][scene] = {k: float(np.nanmean([r[k] for r in rows])) for k in METRICS}
        out["scenes"][scene]["flicker"] = out["temporal"][scene]
    allrows = [by_p[p][0] for plist in pairs.values() for p in plist]
    out["overall"] = {k: float(np.nanmean([r[k] for r in allrows])) for k in METRICS}
    out["overall"]["flicker"] = float(np.nanmean(list(out["temporal"].values())))
    out["overall"]["halo_score"] = halo_score(out["overall"])
    for scene in out["scenes"]:
        out["scenes"][scene]["halo_score"] = halo_score(out["scenes"][scene])
    return out


def halo_score(m):
    """Headline, lower is better: % of silhouette-band pixels that stay wrong after allowing +-2 px shifts."""
    return 100.0 * m["halo_area"]


def compare(result, baseline, metric="tol_band"):
    """Paired per-frame comparison vs a baseline result: mean delta, relative delta, win rate (lower metric wins)."""
    d = np.array([result["frames"][p][metric] - baseline["frames"][p][metric] for p in baseline["frames"]])
    base = np.mean([baseline["frames"][p][metric] for p in baseline["frames"]])
    return dict(
        delta=float(d.mean()),
        rel=float(d.mean() / base),
        stderr=float(d.std(ddof=1) / np.sqrt(len(d))),
        wins=int((d < 0).sum()),
        n=len(d),
    )


def table(results, scene_detail=True):
    cols = ["halo_score", "tol_band", "invented", "lost", "ghost", "smear", "flicker", "band_mae", "mae"]
    lines = [f"{'generator':<16}" + "".join(f"{c:>11}" for c in cols)]
    for r in results:
        lines.append(f"{r['name'][:16]:<16}" + "".join(f"{r['overall'][c]:11.4f}" for c in cols))
    if scene_detail:
        for scene in results[0]["scenes"]:
            lines.append(f"-- scene {scene}")
            for r in results:
                lines.append(f"{r['name'][:16]:<16}" + "".join(f"{r['scenes'][scene][c]:11.4f}" for c in cols))
    return "\n".join(lines)


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument(
        "--generator-cmd",
        action="append",
        default=[],
        help="shell template with {prev} {cur} {vel} {pres} {dprev} {dcur} {out}",
    )
    ap.add_argument("--generator-py", action="append", default=[], help="file.py:function")
    ap.add_argument("--builtin", default="", help="comma list of builtin names, or 'all'")
    ap.add_argument(
        "--name", action="append", default=[], help="label for each --generator-cmd/--generator-py (in order)"
    )
    ap.add_argument("--scenes", default=None, help="comma list: turn,ride,run")
    ap.add_argument("--vel", choices=["composed", "naive"], default="composed")
    ap.add_argument("--workers", type=int, default=None)
    ap.add_argument("--save-dir", default=None, help="write generated PNGs here (per generator subfolder)")
    ap.add_argument("--json", default=None)
    args = ap.parse_args()
    pairs = default_pairs(args.scenes.split(",") if args.scenes else None)
    jobs = []
    names = list(args.name)
    for template in args.generator_cmd:
        jobs.append((names.pop(0) if names else "cmd", ("cmd", template)))
    for spec in args.generator_py:
        file, func = spec.rsplit(":", 1)
        sys.path.insert(0, os.path.dirname(os.path.abspath(file)))
        module = __import__(os.path.splitext(os.path.basename(file))[0])
        jobs.append((names.pop(0) if names else func, getattr(module, func)))
    if args.builtin:
        import generators

        wanted = list(generators.GENERATORS) if args.builtin == "all" else args.builtin.split(",")
        for n in wanted:
            jobs.append((n, generators.GENERATORS[n]))
    results = []
    for name, gen in jobs:
        save = os.path.join(args.save_dir, name) if args.save_dir else None
        res = evaluate(gen, name=name, pairs=pairs, workers=args.workers, vel=args.vel, save_dir=save)
        results.append(res)
        print("{} done in {:.1f}s".format(name, res["seconds"]), file=sys.stderr)
    print(table(results))
    if len(results) > 1:
        print(
            "\npaired vs first ({}): metric tol_band  (rel delta, wins/frames; negative = better)".format(
                results[0]["name"]
            )
        )
        for r in results[1:]:
            c = compare(r, results[0])
            stderr = 100 * c["stderr"] / max(results[0]["overall"]["tol_band"], 1e-9)
            print(f"{r['name'][:16]:<16} {100 * c['rel']:+6.1f}% +-{stderr:.1f}%  wins {c['wins']}/{c['n']}")
    if args.json:
        Path(args.json).write_text(json.dumps(results, indent=1))


if __name__ == "__main__":
    main()
