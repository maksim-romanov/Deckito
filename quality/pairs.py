"""Pick benchmark triples. Run once: python3 pairs.py  (writes pairs.json)."""

import json
from pathlib import Path

import fgmetric as f
import numpy as np

SCENES = {"turn": (8310, 8399), "ride": (187470, 187505), "run": (210030, 210095)}
BLOCK = {"turn": 6, "ride": 6, "run": 8}
TARGET_COMPOSED_MEDIAN = {"turn": 100.0, "ride": 40.0, "run": 40.0}


def speeds(a, b):
    out = {}
    for n in range(a, b + 1):
        v = np.fromfile(f.path(n, "copy_velocity"), np.float16).reshape(f.H, f.W, 2).astype(np.float32)
        out[n] = float(np.median(np.hypot(v[..., 0], v[..., 1])))
    return out


def regular(sp, p):
    """Frame P sits at ~t=0.5 between P-1 and P+1 if the camera moved equally far in both steps."""
    a, b = sp[p], sp[p + 1]
    return 0.42 <= a / (a + b) <= 0.58


def choose():
    chosen = {}
    for scene, (a, b) in SCENES.items():
        sp = speeds(a, b)
        k = BLOCK[scene]
        best = None
        for start in range(a + 1, b - k + 1):
            block = list(range(start, start + k))
            if not all(regular(sp, p) for p in block):
                continue
            composed = np.mean([sp[p + 1] + sp[p] for p in block])
            score = abs(composed - TARGET_COMPOSED_MEDIAN[scene])
            if best is None or score < best[0]:
                best = (score, block, composed)
        chosen[scene] = dict(frames=best[1], composed_median=round(best[2], 1))
    return chosen


if __name__ == "__main__":
    c = choose()
    Path("pairs.json").write_text(json.dumps(c, indent=1))
    print(json.dumps(c))
