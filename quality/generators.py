"""Reference generators: a numpy port of the production shaders plus deliberately degraded variants.

Every generator has the plug-in signature
    fn(prev_hudless, cur_hudless, vel, depth_prev, depth_cur, presented) -> HxWx3 uint8 RGB
(prev/cur float32 HxWx3 in [0,1], vel float32 HxWx2 current->previous in pixels over the WHOLE
prev..cur interval, depths float32 HxW reverse-Z, presented uint8 HxWx3 of the current frame).
"""

import numpy as np
from fgmetric import _XX, _YY, bilinear, nearest


def smoothstep(lo, hi, x):
    t = np.clip((x - lo) / (hi - lo), 0, 1)
    return t * t * (3 - 2 * t)


def dilate_flow(vel, depth, radius):
    """Velocity of the nearest-depth (largest reverse-Z) sample in a (2r+1)^2 window (dilate.comp)."""
    if radius <= 0:
        return vel
    best_d, best_v = depth, vel
    for axis in (1, 0):
        n = best_d.shape[axis]
        pd = np.pad(best_d, [(radius, radius) if i == axis else (0, 0) for i in range(2)], mode="edge")
        pv = np.pad(best_v, [(radius, radius) if i == axis else (0, 0) for i in range(2)] + [(0, 0)], mode="edge")
        cd, cv = best_d, best_v
        for s in range(2 * radius + 1):
            sl = [slice(None)] * 2
            sl[axis] = slice(s, s + n)
            d, v = pd[tuple(sl)], pv[tuple(sl)]
            better = d > cd
            cd = np.where(better, d, cd)
            cv = np.where(better[..., None], v, cv)
        best_d, best_v = cd, cv
    return best_v


def shader(
    prev,
    cur,
    vel,
    depth_prev,
    depth_cur,
    presented,
    t=0.5,
    radius=2,
    cons=(0.03, 0.12),
    occ=(0.10, 0.30),
    hud=0.05,
    mode="full",
):
    """numpy port of dilate.comp + interpolate.comp. mode: full | flow_only | prev_only | cur_only."""
    flow_tex = dilate_flow(vel, depth_cur, radius)
    first = flow_tex
    flow = nearest(flow_tex, _XX - (1 - t) * first[..., 0], _YY - (1 - t) * first[..., 1])
    from_prev = bilinear(prev, _XX + t * flow[..., 0], _YY + t * flow[..., 1])
    from_cur = bilinear(cur, _XX - (1 - t) * flow[..., 0], _YY - (1 - t) * flow[..., 1])
    if mode == "prev_only":
        gen = from_prev
    elif mode == "cur_only":
        gen = from_cur
    else:
        disagreement = np.abs(from_prev - from_cur).max(-1)
        fallback = smoothstep(cons[0], cons[1], disagreement)[..., None]
        dp = bilinear(depth_prev, _XX + t * flow[..., 0], _YY + t * flow[..., 1])
        dc = bilinear(depth_cur, _XX - (1 - t) * flow[..., 0], _YY - (1 - t) * flow[..., 1])
        mism = np.abs(dc - dp) / np.maximum(np.maximum(dc, dp), 1e-7)
        occluded = smoothstep(occ[0], occ[1], mism)[..., None]
        warped = from_prev + (from_cur - from_prev) * t
        warped = warped + (from_cur - warped) * (0 if mode == "flow_only" else occluded)
        gen = warped if mode == "flow_only" else warped + (from_cur - warped) * fallback
    out = np.clip(gen, 0, 1)
    pres = presented.astype(np.float32) / 255.0
    diff = np.abs(pres - np.clip(cur, 0, 1)).max(-1)
    out = np.where((diff > hud)[..., None], pres, out)
    return np.round(out * 255).astype(np.uint8)


def make(**kw):
    return lambda prev, cur, vel, dprev, dcur, pres: shader(prev, cur, vel, dprev, dcur, pres, **kw)


def blend50(prev, cur, vel, dprev, dcur, pres):
    return np.round(np.clip(0.5 * prev + 0.5 * cur, 0, 1) * 255).astype(np.uint8)


def copy_cur(prev, cur, vel, dprev, dcur, pres):
    return np.round(np.clip(cur, 0, 1) * 255).astype(np.uint8)


def copy_prev(prev, cur, vel, dprev, dcur, pres):
    return np.round(np.clip(prev, 0, 1) * 255).astype(np.uint8)


def blend_dep_pos(prev, cur, vel, dprev, dcur, pres):
    """Plain (non-dilated) backward warp of the current frame by half the flow, nothing else."""
    return shader(prev, cur, vel, dprev, dcur, pres, radius=0, mode="cur_only")


GENERATORS = {
    "np-port": make(),
    "blend50": blend50,
    "copy-cur": copy_cur,
    "copy-prev": copy_prev,
    "flow-only": make(mode="flow_only"),
    "warp-prev-only": make(mode="prev_only"),
    "warp-cur-only": make(mode="cur_only"),
    "r0": make(radius=0),
    "r2": make(radius=2),
    "r6": make(radius=6),
    "occ-strict": make(occ=(0.02, 0.08)),
    "occ-off": make(occ=(5.0, 6.0)),
    "cons-strict": make(cons=(0.005, 0.03)),
    "cons-off": make(cons=(5.0, 6.0)),
}
