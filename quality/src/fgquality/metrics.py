"""Ground-truth triplets and the halo metrics that score a generated frame against them.

Benchmark ("skip-2 triplet"): for consecutive real frames (P-1, P, P+1) the generator receives
previous=P-1, current=P+1, a COMPOSED velocity (P+1 -> P-1), depth of both, presented=swapchain(P+1)
and must produce frame P at t=0.5. The real P (hudless) is the ground truth.
Pure functions on arrays and triplets; it does not read files or the environment and does not run a generator.
"""

import functools
from dataclasses import dataclass
from typing import Any

import numpy as np
from numpy.typing import NDArray

from fgquality.domain import Frame, FrameSource, Triplet
from fgquality.imaging import box_any, grid, luma_rec601, maxpool, neighbour_max_diff, sobel

HUD_DIFFERENCE_THRESHOLD = 0.05  # absolute RGB difference in [0, 1]
BAD_ERROR_THRESHOLD = 0.12  # absolute RGB error in [0, 1]
BAND_RADIUS = 16
NEAR_RADIUS = 4
HUD_DILATION_RADIUS = 3
GHOST_TAU = 0.02
HALO_TAU = 0.06
TOL_RADIUS = 2
GRADIENT_POOL_RADIUS = 2
BYTE_MAX = 255.0


@dataclass(frozen=True, slots=True, kw_only=True)
class Regions:
    """Truth-side masks and gradients of a triplet; independent of the generator."""

    edge: NDArray[np.bool_]
    band: NDArray[np.bool_]
    near: NDArray[np.bool_]
    valid: NDArray[np.bool_]
    gt_grad: NDArray[np.float32]
    gt_grad_max: NDArray[np.float32]


def compose_velocity(
    velocity_next: NDArray[np.float32],
    depth_next: NDArray[np.float32],
    velocity_middle: NDArray[np.float32],
    depth_middle: NDArray[np.float32],
    tolerance: float = 0.10,
    fallback_scale: float = 2.0,
) -> tuple[NDArray[np.float32], NDArray[np.bool_]]:
    """Flow P+1 -> P-1 (pixel units, same convention as the game: prev = p + V).

    V(p) = V_{P+1}(p) + V_P(q), q = p + V_{P+1}(p); V_P is looked up in the 3x3 neighbourhood of q
    on the sample whose depth best matches the depth of p (same surface). Where no sample matches
    within `tolerance` relative depth (the surface was hidden in P) fall back to `fallback_scale`*V_{P+1}
    (2 for one hop; (n+1)/n for a flow that already spans n frames).
    Returns (flow, valid).
    """
    height, width = depth_next.shape
    rows, columns = grid(height, width)
    target_x = columns + velocity_next[..., 0]
    target_y = rows + velocity_next[..., 1]
    centre_x = np.clip(np.floor(target_x + 0.5).astype(np.int32), 0, width - 1)
    centre_y = np.clip(np.floor(target_y + 0.5).astype(np.int32), 0, height - 1)
    best = np.full((height, width), np.inf, np.float32)
    flow = np.zeros((height, width, 2), np.float32)
    for dy in (-1, 0, 1):
        for dx in (-1, 0, 1):
            x = np.clip(centre_x + dx, 0, width - 1)
            y = np.clip(centre_y + dy, 0, height - 1)
            sample_depth = depth_middle[y, x]
            mismatch = np.abs(sample_depth - depth_next) / np.maximum(np.maximum(sample_depth, depth_next), 1e-7)
            better = mismatch < best
            best = np.where(better, mismatch, best)
            flow = np.where(better[..., None], velocity_middle[y, x], flow)
    valid = best < tolerance
    composed = np.where(valid[..., None], velocity_next + flow, fallback_scale * velocity_next)
    return composed.astype(np.float32), valid


def make_triplet(previous: Frame, middle: Frame, current: Frame, *, frame_index: int) -> Triplet:
    """Everything a generator is given for the ground-truth frame `middle`, plus the ground truth."""
    flow, valid = compose_velocity(current.velocity, current.depth, middle.velocity, middle.depth)
    return Triplet(
        frame_index=frame_index,
        previous=previous.hudless,
        current=current.hudless,
        velocity=flow,
        depth_previous=previous.depth,
        depth_current=current.depth,
        presented=current.swapchain,
        truth=np.clip(middle.hudless, 0, 1),
        truth_swapchain=middle.swapchain,
        truth_depth=middle.depth,
        truth_velocity=middle.velocity,
        composed_valid=valid,
        naive_velocity=2.0 * current.velocity,
    )


def triplet_at(source: FrameSource, frame_index: int) -> Triplet:
    """The triplet of real frames `frame_index - 1`, `frame_index` and `frame_index + 1` of `source`."""
    return make_triplet(
        source.frame(frame_index - 1), source.frame(frame_index), source.frame(frame_index + 1), frame_index=frame_index
    )


def edge_masks(
    depth: NDArray[np.float32],
    velocity: NDArray[np.float32],
    depth_jump: float = 0.12,
    velocity_jump: float = 4.0,
    velocity_relative: float = 0.25,
) -> tuple[NDArray[np.bool_], NDArray[np.bool_]]:
    """Silhouette pixels: relative depth jump (reverse-Z -> log ratio) or velocity discontinuity."""
    log_depth = np.log(np.maximum(depth, 1e-6))
    depth_edges = neighbour_max_diff(log_depth) > depth_jump
    speed = np.hypot(velocity[..., 0], velocity[..., 1])
    velocity_difference = np.maximum(neighbour_max_diff(velocity[..., 0]), neighbour_max_diff(velocity[..., 1]))
    velocity_edges = velocity_difference > np.maximum(velocity_jump, velocity_relative * speed)
    return depth_edges, velocity_edges


def hud_mask(triplet: Triplet) -> NDArray[np.bool_]:
    """Pixels where the swapchain differs from the hudless buffer in P or P+1 (HUD, labels)."""
    mask = np.zeros(triplet.truth.shape[:2], bool)
    for swapchain, hudless in (
        (triplet.truth_swapchain, triplet.truth),
        (triplet.presented, np.clip(triplet.current, 0, 1)),
    ):
        difference = np.abs(swapchain.astype(np.float32) / BYTE_MAX - hudless).max(-1)
        mask |= difference > HUD_DIFFERENCE_THRESHOLD
    return box_any(mask, HUD_DILATION_RADIUS)


def regions(triplet: Triplet) -> Regions:
    """Truth-side masks for the triplet (generator independent)."""
    depth_edges, velocity_edges = edge_masks(triplet.truth_depth, triplet.truth_velocity)
    edge = depth_edges | velocity_edges
    gt_grad = sobel(luma_rec601(triplet.truth))
    return Regions(
        edge=edge,
        band=box_any(edge, BAND_RADIUS),
        near=box_any(edge, NEAR_RADIUS),
        valid=~hud_mask(triplet),
        gt_grad=gt_grad,
        gt_grad_max=maxpool(gt_grad, GRADIENT_POOL_RADIUS),
    )


def tolerant_error(first: NDArray[Any], second: NDArray[Any], radius: int = TOL_RADIUS) -> NDArray[Any]:
    """Min over shifts |d|<=radius of the channel-mean |first(p) - second(p+d)|.

    Ignores sub-pixel / small misplacement, keeps content that is wrong by more than `radius` pixels (halos, ghosts).
    """
    height, width = first.shape[:2]
    padded = np.pad(second, ((radius, radius), (radius, radius), (0, 0)), mode="edge")
    shifts = (
        np.abs(first - padded[radius + dy : radius + dy + height, radius + dx : radius + dx + width]).mean(-1)
        for dy in range(-radius, radius + 1)
        for dx in range(-radius, radius + 1)
    )
    return functools.reduce(np.minimum, shifts)


def _masked_mean(values: NDArray[Any], mask: NDArray[np.bool_]) -> float:
    return float(values[mask].mean()) if mask.any() else float("nan")


def frame_metrics(
    triplet: Triplet, generated: NDArray[np.uint8], frame_regions: Regions | None = None
) -> tuple[dict[str, float], NDArray[np.float16]]:
    """Scores `generated` (height x width x 3 uint8 RGB) against the triplet's truth.

    Returns the scalar metrics and the signed error map (for the temporal term). Pass `frame_regions` to reuse masks
    that were already computed for this triplet.
    """
    frame_regions = frame_regions or regions(triplet)
    generated_float = generated[..., :3].astype(np.float32) / BYTE_MAX
    truth = triplet.truth
    signed_error = generated_float - truth
    mean_error = np.abs(signed_error).mean(-1)
    max_error = np.abs(signed_error).max(-1)
    valid, band = frame_regions.valid, frame_regions.band & frame_regions.valid
    off_band = (~frame_regions.band) & valid
    near = frame_regions.near & valid

    generated_gradient = sobel(luma_rec601(generated_float))
    excess = np.maximum(generated_gradient - frame_regions.gt_grad_max - GHOST_TAU, 0.0)
    deficit = np.maximum(frame_regions.gt_grad - maxpool(generated_gradient, GRADIENT_POOL_RADIUS) - GHOST_TAU, 0.0)
    denominator = max(float(frame_regions.gt_grad[band].sum()), 1e-6)
    invented = tolerant_error(generated_float, truth)  # generated content that does not exist in the real frame
    lost = tolerant_error(truth, generated_float)  # real content missing from the generated frame
    wrong = np.maximum(invented, lost) > HALO_TAU
    metrics = {
        "tol_band": _masked_mean(0.5 * (invented + lost), band),
        "tol_all": _masked_mean(0.5 * (invented + lost), valid),
        "tol_near": _masked_mean(0.5 * (invented + lost), near),
        "invented": _masked_mean(invented, band),
        "lost": _masked_mean(lost, band),
        "halo_area": _masked_mean(wrong.astype(np.float32), band),
        "halo_area_near": _masked_mean(wrong.astype(np.float32), near),
        "mae": _masked_mean(mean_error, valid),
        "band_mae": _masked_mean(mean_error, band),
        "near_mae": _masked_mean(mean_error, near),
        "off_mae": _masked_mean(mean_error, off_band),
        "bad": _masked_mean((max_error > BAD_ERROR_THRESHOLD).astype(np.float32), valid),
        "band_bad": _masked_mean((max_error > BAD_ERROR_THRESHOLD).astype(np.float32), band),
        "ghost": float(excess[band].sum()) / denominator,
        "smear": float(deficit[band].sum()) / denominator,
        "band_frac": float(band.sum()) / max(int(valid.sum()), 1),
    }
    return metrics, signed_error.astype(np.float16)


def temporal_term(
    first_error: NDArray[np.float16], second_error: NDArray[np.float16], mask: NDArray[np.bool_]
) -> float:
    """Frame-to-frame change of the error signal inside `mask` (the band of both frames): flicker, instability."""
    change = np.abs(second_error.astype(np.float32) - first_error.astype(np.float32)).mean(-1)
    return float(change[mask].mean()) if mask.any() else float("nan")
