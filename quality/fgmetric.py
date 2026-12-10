"""Core of the halo benchmark: data loading, ground-truth triples, metrics.

Benchmark ("skip-2 triple"): for consecutive real frames (P-1, P, P+1) the generator receives
prev=P-1, cur=P+1, a COMPOSED velocity (P+1 -> P-1), depth of both, presented=swapchain(P+1)
and must produce frame P at t=0.5. The real P (hudless) is the ground truth.
"""

import functools
import os

import numpy as np

DATA = (
    os.environ.get("FG_DATA")
    or os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "data", "diag", "163060") + "/"
)
W, H = 1280, 800


# ---------------------------------------------------------------- loading
def _b10g11r11(a):
    a = a.astype(np.uint32)

    def f(bits, e_bits, m_bits):
        e = (bits >> m_bits) & ((1 << e_bits) - 1)
        m = (bits & ((1 << m_bits) - 1)).astype(np.float32)
        return np.where(
            e == 0, np.exp2(-14.0) * m / (1 << m_bits), np.exp2(e.astype(np.float32) - 15) * (1 + m / (1 << m_bits))
        ).astype(np.float32)

    return np.stack([f(a & 0x7FF, 5, 6), f((a >> 11) & 0x7FF, 5, 6), f((a >> 22) & 0x3FF, 5, 5)], -1)


def path(n, kind):
    return f"{DATA}dump-{n:06d}-{kind}.raw"


@functools.lru_cache(maxsize=12)
def load(n):
    hud = _b10g11r11(np.fromfile(path(n, "copy_hudless"), np.uint32).reshape(H, W))
    vel = np.fromfile(path(n, "copy_velocity"), np.float16).reshape(H, W, 2).astype(np.float32)
    depth = np.fromfile(path(n, "copy_depth"), np.float32).reshape(H, W)
    swap = np.fromfile(path(n, "swapchain"), np.uint8).reshape(H, W, 4)[..., [2, 1, 0]].copy()
    return dict(hudless=hud, vel=vel, depth=depth, swap=swap)


_YY, _XX = np.mgrid[0:H, 0:W].astype(np.float32)


def bilinear(img, px, py):
    """Clamp-to-edge bilinear at pixel-centre coordinates (pixel i sits at coordinate i)."""
    px = np.clip(px, 0, W - 1.001)
    py = np.clip(py, 0, H - 1.001)
    x0 = np.floor(px).astype(np.int32)
    y0 = np.floor(py).astype(np.int32)
    tx = px - x0
    ty = py - y0
    if img.ndim == 3:
        tx = tx[..., None]
        ty = ty[..., None]
    a = img[y0, x0]
    b = img[y0, x0 + 1]
    c = img[y0 + 1, x0]
    d = img[y0 + 1, x0 + 1]
    return (a * (1 - tx) + b * tx) * (1 - ty) + (c * (1 - tx) + d * tx) * ty


def nearest(img, px, py):
    x = np.clip(np.floor(px + 0.5).astype(np.int32), 0, W - 1)
    y = np.clip(np.floor(py + 0.5).astype(np.int32), 0, H - 1)
    return img[y, x]


# ---------------------------------------------------------------- velocity composition
def compose_velocity(vel_next, depth_next, vel_mid, depth_mid, tol=0.10, fallback_scale=2.0):
    """Flow P+1 -> P-1 (pixel units, same convention as the game: prev = p + V).

    V(p) = V_{P+1}(p) + V_P(q), q = p + V_{P+1}(p); V_P is looked up in the 3x3 neighbourhood of q
    on the sample whose depth best matches the depth of p (same surface). Where no sample matches
    within `tol` relative depth (the surface was hidden in P) fall back to `fallback_scale`*V_{P+1}
    (2 for one hop; (n+1)/n for a flow that already spans n frames).
    Returns (flow, valid).
    """
    qx = _XX + vel_next[..., 0]
    qy = _YY + vel_next[..., 1]
    cx = np.clip(np.floor(qx + 0.5).astype(np.int32), 0, W - 1)
    cy = np.clip(np.floor(qy + 0.5).astype(np.int32), 0, H - 1)
    best = np.full((H, W), np.inf, np.float32)
    flow = np.zeros((H, W, 2), np.float32)
    for dy in (-1, 0, 1):
        for dx in (-1, 0, 1):
            x = np.clip(cx + dx, 0, W - 1)
            y = np.clip(cy + dy, 0, H - 1)
            d = depth_mid[y, x]
            mism = np.abs(d - depth_next) / np.maximum(np.maximum(d, depth_next), 1e-7)
            better = mism < best
            best = np.where(better, mism, best)
            flow = np.where(better[..., None], vel_mid[y, x], flow)
    valid = best < tol
    out = np.where(valid[..., None], vel_next + flow, fallback_scale * vel_next)
    return out.astype(np.float32), valid


@functools.lru_cache(maxsize=12)
def triple(p):
    """Everything a generator is given for ground-truth frame p, plus the ground truth."""
    a, b, c = load(p - 1), load(p), load(p + 1)
    flow, valid = compose_velocity(c["vel"], c["depth"], b["vel"], b["depth"])
    return dict(
        p=p,
        prev=a["hudless"],
        cur=c["hudless"],
        vel=flow,
        depth_prev=a["depth"],
        depth_cur=c["depth"],
        presented=c["swap"],
        truth=np.clip(b["hudless"], 0, 1),
        truth_swap=b["swap"],
        truth_depth=b["depth"],
        truth_vel=b["vel"],
        composed_valid=valid,
        naive_vel=2.0 * c["vel"],
    )


# ---------------------------------------------------------------- masks and helpers
def box_any(mask, r):
    """Binary dilation by a (2r+1)^2 square via summed-area table."""
    if r <= 0:
        return mask.copy()
    m = np.pad(mask.astype(np.int32), r, mode="constant")
    s = np.pad(np.cumsum(np.cumsum(m, 0), 1), ((1, 0), (1, 0)))
    k = 2 * r + 1
    tot = s[k:, k:] - s[:-k, k:] - s[k:, :-k] + s[:-k, :-k]
    return tot[: mask.shape[0], : mask.shape[1]] > 0


def maxpool(img, r):
    """Square max filter (2r+1) with edge clamp, separable."""
    out = img
    for axis in (0, 1):
        acc = out
        pad = np.pad(out, [(r, r) if i == axis else (0, 0) for i in range(out.ndim)], mode="edge")
        n = out.shape[axis]
        acc = None
        for s in range(2 * r + 1):
            sl = [slice(None)] * out.ndim
            sl[axis] = slice(s, s + n)
            v = pad[tuple(sl)]
            acc = v if acc is None else np.maximum(acc, v)
        out = acc
    return out


def neighbour_max_diff(a):
    """max over 4-neighbours of |a - neighbour| (a: HxW)."""
    d = np.zeros_like(a)
    d[:, 1:] = np.maximum(d[:, 1:], np.abs(a[:, 1:] - a[:, :-1]))
    d[:, :-1] = np.maximum(d[:, :-1], np.abs(a[:, 1:] - a[:, :-1]))
    d[1:] = np.maximum(d[1:], np.abs(a[1:] - a[:-1]))
    d[:-1] = np.maximum(d[:-1], np.abs(a[1:] - a[:-1]))
    return d


def edge_masks(depth, vel, depth_jump=0.12, vel_jump=4.0, vel_rel=0.25):
    """Silhouette pixels: relative depth jump (reverse-Z -> log ratio) or velocity discontinuity."""
    ld = np.log(np.maximum(depth, 1e-6))
    e_depth = neighbour_max_diff(ld) > depth_jump
    speed = np.hypot(vel[..., 0], vel[..., 1])
    dv = np.maximum(neighbour_max_diff(vel[..., 0]), neighbour_max_diff(vel[..., 1]))
    e_vel = dv > np.maximum(vel_jump, vel_rel * speed)
    return e_depth, e_vel


def luma(img):
    return 0.299 * img[..., 0] + 0.587 * img[..., 1] + 0.114 * img[..., 2]


def sobel(g):
    p = np.pad(g, 1, mode="edge")
    gx = (p[:-2, 2:] + 2 * p[1:-1, 2:] + p[2:, 2:]) - (p[:-2, :-2] + 2 * p[1:-1, :-2] + p[2:, :-2])
    gy = (p[2:, :-2] + 2 * p[2:, 1:-1] + p[2:, 2:]) - (p[:-2, :-2] + 2 * p[:-2, 1:-1] + p[:-2, 2:])
    return np.hypot(gx, gy) / 4.0


def hud_mask(t):
    """Pixels where the swapchain differs from the hudless buffer in P or P+1 (HUD, labels)."""
    m = np.zeros((H, W), bool)
    for swap, hud in ((t["truth_swap"], t["truth"]), (t["presented"], np.clip(t["cur"], 0, 1))):
        diff = np.abs(swap.astype(np.float32) / 255.0 - hud).max(-1)
        m |= diff > 0.05
    return box_any(m, 3)


# ---------------------------------------------------------------- metrics
BAND_RADIUS = 16
GHOST_TAU = 0.02


@functools.lru_cache(maxsize=12)
def regions(p):
    """Truth-side masks for frame p (generator independent)."""
    t = triple(p)
    e_depth, e_vel = edge_masks(t["truth_depth"], t["truth_vel"])
    edge = e_depth | e_vel
    band = box_any(edge, BAND_RADIUS)
    near = box_any(edge, 4)
    valid = ~hud_mask(t)
    gt_grad = sobel(luma(t["truth"]))
    return dict(edge=edge, band=band, near=near, valid=valid, gt_grad=gt_grad, gt_grad_max=maxpool(gt_grad, 2))


TOL_RADIUS = 2
HALO_TAU = 0.06


def tolerant_error(a, b, radius=TOL_RADIUS):
    """min over shifts |d|<=radius of the channel-mean |a(p) - b(p+d)|: ignores sub-pixel / small
    misplacement, keeps content that is wrong by more than `radius` pixels (halos, ghosts)."""
    padded = np.pad(b, ((radius, radius), (radius, radius), (0, 0)), mode="edge")
    best = None
    for dy in range(-radius, radius + 1):
        for dx in range(-radius, radius + 1):
            e = np.abs(a - padded[radius + dy : radius + dy + H, radius + dx : radius + dx + W]).mean(-1)
            best = e if best is None else np.minimum(best, e)
    return best


def frame_metrics(p, generated):
    """generated: HxWx3 uint8 RGB. Returns dict of scalars plus the signed error map (for temporal term)."""
    t = triple(p)
    r = regions(p)
    g = generated[..., :3].astype(np.float32) / 255.0
    truth = t["truth"]
    err_c = g - truth
    err = np.abs(err_c).mean(-1)
    emax = np.abs(err_c).max(-1)
    valid, band = r["valid"], r["band"] & r["valid"]
    off = (~r["band"]) & valid
    near = r["near"] & valid

    def mean(x, m):
        return float(x[m].mean()) if m.any() else float("nan")

    gg = sobel(luma(g))
    excess = np.maximum(gg - r["gt_grad_max"] - GHOST_TAU, 0.0)
    deficit = np.maximum(r["gt_grad"] - maxpool(gg, 2) - GHOST_TAU, 0.0)
    denom = max(float(r["gt_grad"][band].sum()), 1e-6)
    invented = tolerant_error(g, truth)  # generated content that does not exist in the real frame
    lost = tolerant_error(truth, g)  # real content missing from the generated frame
    wrong = np.maximum(invented, lost) > HALO_TAU
    out = dict(
        tol_band=mean(0.5 * (invented + lost), band),
        tol_all=mean(0.5 * (invented + lost), valid),
        tol_near=mean(0.5 * (invented + lost), near),
        invented=mean(invented, band),
        lost=mean(lost, band),
        halo_area=mean(wrong.astype(np.float32), band),
        halo_area_near=mean(wrong.astype(np.float32), near),
        mae=mean(err, valid),
        band_mae=mean(err, band),
        near_mae=mean(err, near),
        off_mae=mean(err, off),
        bad=mean((emax > 0.12).astype(np.float32), valid),
        band_bad=mean((emax > 0.12).astype(np.float32), band),
        ghost=float(excess[band].sum()) / denom,
        smear=float(deficit[band].sum()) / denom,
        band_frac=float(band.sum()) / max(int(valid.sum()), 1),
    )
    return out, err_c.astype(np.float16)


def temporal_term(p0, p1, e0, e1):
    """Frame-to-frame change of the error signal inside the band of both frames (flicker / instability)."""
    m = regions(p0)["band"] & regions(p1)["band"] & regions(p0)["valid"] & regions(p1)["valid"]
    d = np.abs(e1.astype(np.float32) - e0.astype(np.float32)).mean(-1)
    return float(d[m].mean()) if m.any() else float("nan")
