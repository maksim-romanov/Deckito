"""Numpy mirror of the GPU passes in crates/fg-gpu/shaders: scatter.comp, resolve.comp, interpolate.comp.

`scatter_keys`, `resolve_keys` and `generate_frame` reproduce the three shaders with the same float32 arithmetic
and integer key packing. `dilate_by_depth` and `interpolate` are the older two-pass design, kept for the
evaluation scripts; they do not mirror any shader any more.

Input frames are display-referred floats in [0, 1] (the HUD-less image), the velocity maps
current -> previous in pixels, and `presented` is the real current frame with HUD.
"""

from dataclasses import dataclass
from typing import Any

import numpy as np
from numpy.typing import NDArray
from scipy.ndimage import map_coordinates

GRAYSCALE_NDIM = 2
HUD_DIFFERENCE_THRESHOLD = 0.05


@dataclass(frozen=True, slots=True, kw_only=True)
class InterpolateOptions:
    t: float = 0.5
    consistency_low: float = 0.03
    consistency_high: float = 0.12
    hud_threshold: float = HUD_DIFFERENCE_THRESHOLD
    occlusion_low: float = 0.10
    occlusion_high: float = 0.30
    fallback_to: str = "current"
    cubic: bool = False


def _sample(image: np.ndarray, x: np.ndarray, y: np.ndarray) -> np.ndarray:
    """Bilinear sampling with clamped borders, like the GPU sampler."""
    if image.ndim == GRAYSCALE_NDIM:
        return map_coordinates(image, [y, x], order=1, mode="nearest").astype(np.float32)
    return np.stack(
        [map_coordinates(image[..., channel], [y, x], order=1, mode="nearest") for channel in range(image.shape[-1])],
        axis=-1,
    ).astype(np.float32)


def catmull_rom_sample(image: np.ndarray, x: np.ndarray, y: np.ndarray) -> np.ndarray:
    """Catmull-Rom (a = 0.5) sampling with clamped borders, as a 4x4 tap reference."""
    height, width = image.shape[:2]
    x0, y0 = np.floor(x), np.floor(y)
    fraction_x, fraction_y = (x - x0)[..., None], (y - y0)[..., None]

    def weights(fraction: NDArray[np.float32]) -> list[NDArray[np.float32]]:
        square, cube = fraction * fraction, fraction * fraction * fraction
        return [
            (-0.5 * cube + square - 0.5 * fraction),
            (1.5 * cube - 2.5 * square + 1.0),
            (-1.5 * cube + 2.0 * square + 0.5 * fraction),
            (0.5 * cube - 0.5 * square),
        ]

    weight_x, weight_y = weights(fraction_x), weights(fraction_y)
    result = np.zeros(x.shape + image.shape[2:], dtype=np.float32)
    for j in range(4):
        row_index = np.clip(y0.astype(np.int32) + j - 1, 0, height - 1)
        for i in range(4):
            column_index = np.clip(x0.astype(np.int32) + i - 1, 0, width - 1)
            result += weight_x[i] * weight_y[j] * image[row_index, column_index]
    return result


def chain_velocity(current_velocity: np.ndarray, previous_velocity: np.ndarray) -> np.ndarray:
    """Velocity from the current frame to the frame before the previous one, through the previous."""
    height, width = current_velocity.shape[:2]
    ys, xs = np.mgrid[0:height, 0:width].astype(np.float32)
    moved_x, moved_y = xs + current_velocity[..., 0], ys + current_velocity[..., 1]
    second = np.stack([_sample(previous_velocity[..., k].copy(), moved_x, moved_y) for k in range(2)], axis=-1)
    return current_velocity + second


def dilate_by_depth(velocity: np.ndarray, depth: np.ndarray, radius: int) -> np.ndarray:
    """Per pixel, the velocity of the closest surface (largest reverse-Z) in the window."""
    height, width = depth.shape
    padded_depth = np.pad(depth, radius, mode="edge")
    padded_velocity = np.pad(velocity, ((radius, radius), (radius, radius), (0, 0)), mode="edge")
    closest_depth = depth.copy()
    dilated = velocity.copy()
    for dy in range(-radius, radius + 1):
        for dx in range(-radius, radius + 1):
            window = (slice(radius + dy, radius + dy + height), slice(radius + dx, radius + dx + width))
            closer = padded_depth[window] > closest_depth
            closest_depth = np.where(closer, padded_depth[window], closest_depth)
            dilated = np.where(closer[..., None], padded_velocity[window], dilated)
    return dilated


def _smoothstep(low: float, high: float, value: np.ndarray) -> np.ndarray:
    scaled = np.clip((value - low) / (high - low), 0.0, 1.0)
    return scaled * scaled * (3.0 - 2.0 * scaled)


def _nearest(image: np.ndarray, x: np.ndarray, y: np.ndarray) -> np.ndarray:
    height, width = image.shape[:2]
    return image[
        np.clip(np.floor(y + 0.5).astype(np.int32), 0, height - 1),
        np.clip(np.floor(x + 0.5).astype(np.int32), 0, width - 1),
    ]


def interpolate(
    previous: np.ndarray,
    current: np.ndarray,
    presented: np.ndarray,
    flow: np.ndarray,
    *,
    depth_previous: np.ndarray | None = None,
    depth_current: np.ndarray | None = None,
    options: InterpolateOptions | None = None,
) -> np.ndarray:
    """Generated frame at moment `options.t` from a velocity field (pixels per real frame).

    Bidirectional warp, then hole filling and HUD handling from `presented`. Returns float RGB.
    """
    options = options or InterpolateOptions()
    t = options.t
    height, width = current.shape[:2]
    ys, xs = np.mgrid[0:height, 0:width].astype(np.float32)

    def flow_at(x: np.ndarray, y: np.ndarray) -> np.ndarray:
        return flow[
            np.clip(np.floor(y + 0.5).astype(np.int32), 0, height - 1),
            np.clip(np.floor(x + 0.5).astype(np.int32), 0, width - 1),
        ]

    flow_at_output = flow_at(xs, ys)
    moved = flow_at(xs - (1 - t) * flow_at_output[..., 0], ys - (1 - t) * flow_at_output[..., 1])

    sample = catmull_rom_sample if options.cubic else _sample
    from_previous = sample(previous, xs + t * moved[..., 0], ys + t * moved[..., 1])
    from_current = sample(current, xs - (1 - t) * moved[..., 0], ys - (1 - t) * moved[..., 1])
    disagreement = np.abs(from_previous - from_current).max(axis=-1)
    fallback_weight = _smoothstep(options.consistency_low, options.consistency_high, disagreement)[..., None]
    warped = from_previous * (1 - t) + from_current * t
    if depth_previous is not None and depth_current is not None:
        depth_at_previous = _nearest(depth_previous, xs + t * moved[..., 0], ys + t * moved[..., 1])
        depth_at_current = _nearest(depth_current, xs - (1 - t) * moved[..., 0], ys - (1 - t) * moved[..., 1])
        mismatch = np.abs(depth_at_current - depth_at_previous) / np.maximum(
            np.maximum(depth_at_current, depth_at_previous), 1e-7
        )
        occluded = _smoothstep(options.occlusion_low, options.occlusion_high, mismatch)[..., None]
        warped = warped * (1 - occluded) + from_current * occluded
    if options.fallback_to == "current":
        fallback_image = from_current
    elif options.fallback_to == "blend":
        fallback_image = (1 - t) * previous + t * current
    else:
        fallback_image = warped
    generated = warped * (1 - fallback_weight) + fallback_image * fallback_weight

    difference = np.abs(presented - np.clip(current, 0.0, 1.0)).max(axis=-1)
    is_hud = (difference > options.hud_threshold)[..., None]
    return np.where(is_hud, presented, generated).astype(np.float32)


DEPTH_BITS = 12
DEPTH_LEVELS = (1 << DEPTH_BITS) - 1
DEPTH_LOG2_RANGE = 24.0
DEPTH_FLOOR = 1e-30
INDEX_BITS = 20
INDEX_MASK = (1 << INDEX_BITS) - 1
RELATIVE_FLOOR = 1e-7
FLAG_BIT = 1
LEAK_REACH = 2
HOLE_STEPS = (1, 2, 3, 4, 6, 8, 12, 16, 24, 32, 48, 64)
HOLE_DIRECTIONS = ((-1, -1), (0, -1), (1, -1), (-1, 0), (1, 0), (-1, 1), (0, 1), (1, 1))
AXES = ((1, 0), (0, 1), (1, 1), (-1, 1))
CRACK_REACH = 2
SURFACE_LOW = 0.15
SURFACE_HIGH = 0.4
BORDER_FADE = 4.0
BORDER_BIAS = 0.125
HUD_TOLERANCE = 0.03
HUD_COLOUR_EPSILON = 0.02
HUD_MASK_LOW = 0.03
HUD_MASK_HIGH = 0.13
HUD_SNAP_LOW = 0.75
HUD_SNAP_HIGH = 0.90
HUD_DEVIATION_CAP = 0.10
GAIN_BIAS = 0.02
GAIN_LIMIT = 1.5
VIGNETTE_OUTER = 1.41421356
FILL_CRACK = 1
FILL_DISOCCLUSION = 2
FILL_NOTHING = 3
SHORTEST_UNSET = 1 << 20
FAR_UNSET = 1e30
SHORTEST_REACH_FACTOR = 2
NEARER_REAL_SWITCH = 0.5
WEIGHT_SUM_FLOOR = 1e-3


@dataclass(frozen=True, slots=True, kw_only=True)
class GeneratorOptions:
    """Push-constant values of the three passes (defaults of fg_gpu::Config)."""

    t: float = 0.5
    edge_threshold: float = 0.15
    edge_consistency: float = 0.10
    leak_threshold: float = 0.30
    far_tolerance: float = 0.15
    consistency_low: float = 0.03
    consistency_high: float = 0.12
    hud_tolerance: float = HUD_TOLERANCE
    occlusion_low: float = 0.10
    occlusion_high: float = 0.30
    vignette: float = 0.0


@dataclass(frozen=True, slots=True, kw_only=True)
class GeneratorInputs:
    """The six textures the GPU passes read; velocity in pixels (current to previous), depth reverse-Z."""

    previous: NDArray[np.float32]
    current: NDArray[np.float32]
    presented: NDArray[np.float32]
    velocity: NDArray[np.float32]
    depth_previous: NDArray[np.float32]
    depth_current: NDArray[np.float32]


@dataclass(frozen=True, slots=True, kw_only=True)
class ResolvedSurfaces:
    """Output of the resolve pass: flow and depth of the winning surface per pixel; `covered` marks valid ones."""

    flow: NDArray[np.float32]
    depth: NDArray[np.float32]
    covered: NDArray[np.bool_]


def _relative_difference(first: NDArray[np.float32], second: NDArray[np.float32]) -> NDArray[np.float32]:
    return np.abs(first - second) / np.maximum(np.maximum(first, second), np.float32(RELATIVE_FLOOR))


def _pixel_grid(height: int, width: int) -> tuple[NDArray[np.float32], NDArray[np.float32]]:
    ys, xs = np.mgrid[0:height, 0:width].astype(np.float32)
    return xs, ys


def _is_silhouette(depth: NDArray[np.float32], edge_threshold: float) -> NDArray[np.bool_]:
    """True where any 8-neighbour (outside the screen counts as depth 0) differs in depth by more than the threshold."""
    height, width = depth.shape
    padded = np.pad(depth, 1, mode="constant", constant_values=0.0)
    edge = np.zeros(depth.shape, dtype=np.bool_)
    for dy, dx in HOLE_DIRECTIONS:
        neighbour = padded[1 + dy : 1 + dy + height, 1 + dx : 1 + dx + width]
        edge |= _relative_difference(neighbour, depth) > np.float32(edge_threshold)
    return edge


def scatter_keys(inputs: GeneratorInputs, options: GeneratorOptions) -> NDArray[np.uint32]:
    """Scatter pass: per output pixel the key (log2 depth bits << 20 | source index + 1) of the nearest surface."""
    depth = inputs.depth_current
    height, width = depth.shape
    xs, ys = _pixel_grid(height, width)
    previous_x, previous_y = xs + inputs.velocity[..., 0], ys + inputs.velocity[..., 1]
    previous_colour = _sample(inputs.previous, previous_x, previous_y)
    previous_depth = _nearest(inputs.depth_previous, previous_x, previous_y)
    disagreement = np.abs(previous_colour - inputs.current).max(axis=-1)
    mismatch = _relative_difference(depth, previous_depth)
    maybe_edge = (mismatch < np.float32(options.occlusion_low)) & (disagreement > np.float32(options.edge_consistency))
    skipped = maybe_edge & _is_silhouette(depth, options.edge_threshold)

    remaining = np.float32(1.0 - options.t)
    target_x = np.floor(xs + remaining * inputs.velocity[..., 0] + np.float32(0.5)).astype(np.int64)
    target_y = np.floor(ys + remaining * inputs.velocity[..., 1] + np.float32(0.5)).astype(np.int64)
    inside = (target_x >= 0) & (target_x < width) & (target_y >= 0) & (target_y < height)
    kept = inside & ~skipped

    log_depth = np.log2(np.maximum(depth, np.float32(DEPTH_FLOOR))) + np.float32(DEPTH_LOG2_RANGE)
    scaled = log_depth * np.float32(DEPTH_LEVELS / DEPTH_LOG2_RANGE) + np.float32(0.5)
    depth_bits = np.clip(scaled, 0.0, DEPTH_LEVELS).astype(np.uint32)
    index = (np.arange(height * width, dtype=np.uint32) + np.uint32(1)).reshape(height, width)
    keys = (depth_bits << np.uint32(INDEX_BITS)) | index

    cells = np.zeros(height * width, dtype=np.uint32)
    np.maximum.at(cells, (target_y * width + target_x)[kept], keys[kept])
    return cells.reshape(height, width)


def _decode_depth(keys: NDArray[np.uint32]) -> NDArray[np.float32]:
    bits = (keys >> np.uint32(INDEX_BITS)).astype(np.float32)
    decoded = np.exp2(bits * np.float32(DEPTH_LOG2_RANGE / DEPTH_LEVELS) - np.float32(DEPTH_LOG2_RANGE))
    return np.where(bits == 0, np.float32(0.0), decoded).astype(np.float32)


def _brightness_robust_disagreement(
    from_previous: NDArray[np.float32], from_current: NDArray[np.float32]
) -> NDArray[np.float32]:
    """Largest channel difference of the two taps after each is scaled halfway towards the other's brightness."""
    ratio = (from_current.mean(axis=-1) + np.float32(GAIN_BIAS)) / (from_previous.mean(axis=-1) + np.float32(GAIN_BIAS))
    gain = np.clip(np.sqrt(ratio), np.float32(1 / GAIN_LIMIT), np.float32(GAIN_LIMIT))[..., None]
    return np.abs(from_previous * gain - from_current / gain).max(axis=-1).astype(np.float32)


def resolve_keys(
    keys: NDArray[np.uint32], velocity: NDArray[np.float32], options: GeneratorOptions
) -> ResolvedSurfaces:
    """Resolve pass: decodes each winner into flow, depth and validity, dropping background leaked through cracks."""
    height, width = keys.shape
    occupied = keys != 0
    depth = _decode_depth(keys)
    padded = np.pad(np.where(occupied, depth, np.float32(-1.0)), LEAK_REACH, mode="constant", constant_values=-1.0)

    def shifted(dy: int, dx: int) -> NDArray[np.float32]:
        return padded[LEAK_REACH + dy : LEAK_REACH + dy + height, LEAK_REACH + dx : LEAK_REACH + dx + width]

    limit = depth * np.float32(1.0 + options.leak_threshold)
    leaked = np.zeros(keys.shape, dtype=np.bool_)
    for reach in range(1, LEAK_REACH + 1):
        for dx, dy in AXES:
            leaked |= (shifted(dy * reach, dx * reach) > limit) & (shifted(-dy * reach, -dx * reach) > limit)
    covered = occupied & ~leaked

    winner = np.where(occupied, (keys & np.uint32(INDEX_MASK)) - np.uint32(1), np.uint32(0)).astype(np.int64)
    flow = velocity.reshape(-1, 2)[winner].reshape(height, width, 2)
    stored = (depth.view(np.uint32) | np.uint32(FLAG_BIT)) & ~np.uint32(FLAG_BIT)
    return ResolvedSurfaces(
        flow=np.where(covered[..., None], flow, np.float32(0.0)).astype(np.float32),
        depth=np.where(covered, stored.view(np.float32), np.float32(0.0)).astype(np.float32),
        covered=covered,
    )


def _padded_lookup(resolved: ResolvedSurfaces) -> tuple[NDArray[np.float32], NDArray[np.float32], NDArray[np.bool_]]:
    margin = max(HOLE_STEPS)
    flow = np.pad(resolved.flow, ((margin, margin), (margin, margin), (0, 0)))
    depth = np.pad(resolved.depth, margin)
    covered = np.pad(resolved.covered, margin)
    return flow, depth, covered


def fill_holes(resolved: ResolvedSurfaces, options: GeneratorOptions) -> tuple[NDArray[np.float32], NDArray[np.int8]]:
    """Flow and fill kind (0 none, 1 crack, 2 disocclusion, 3 nothing) per pixel; covered pixels keep their flow."""
    margin = max(HOLE_STEPS)
    padded_flow, padded_depth, padded_covered = _padded_lookup(resolved)
    hole_y, hole_x = np.nonzero(~resolved.covered)
    count = hole_y.size

    def lookup(dy: NDArray[np.int64] | int, dx: NDArray[np.int64] | int) -> tuple[Any, Any, Any]:
        rows, columns = hole_y + margin + dy, hole_x + margin + dx
        return padded_flow[rows, columns], padded_depth[rows, columns], padded_covered[rows, columns]

    thin = np.zeros(count, dtype=np.bool_)
    nearest_depth = np.full(count, -1.0, dtype=np.float32)
    nearest_flow = np.zeros((count, 2), dtype=np.float32)
    for dx, dy in AXES:
        forward = np.zeros(count, dtype=np.bool_)
        backward = np.zeros(count, dtype=np.bool_)
        for reach in range(1, CRACK_REACH + 1):
            for sign in (1, -1):
                flow, depth, covered = lookup(dy * sign * reach, dx * sign * reach)
                forward |= covered & (sign == 1)
                backward |= covered & (sign == -1)
                nearer = covered & (depth > nearest_depth)
                nearest_depth = np.where(nearer, depth, nearest_depth)
                nearest_flow = np.where(nearer[:, None], flow, nearest_flow)
        thin |= forward & backward
    crack = thin & (nearest_depth >= 0.0)

    hit = np.zeros((len(HOLE_DIRECTIONS), count), dtype=np.bool_)
    found_flow = np.zeros((len(HOLE_DIRECTIONS), count, 2), dtype=np.float32)
    found_depth = np.zeros((len(HOLE_DIRECTIONS), count), dtype=np.float32)
    hit_step = np.zeros((len(HOLE_DIRECTIONS), count), dtype=np.int64)
    for direction, (dx, dy) in enumerate(HOLE_DIRECTIONS):
        for step in HOLE_STEPS:
            flow, depth, covered = lookup(dy * step, dx * step)
            first = covered & ~hit[direction]
            hit[direction] |= first
            found_flow[direction] = np.where(first[:, None], flow, found_flow[direction])
            found_depth[direction] = np.where(first, depth, found_depth[direction])
            hit_step[direction] = np.where(first, step, hit_step[direction])
    shortest = np.where(hit, hit_step, SHORTEST_UNSET).min(axis=0)
    near_enough = hit & (hit_step <= SHORTEST_REACH_FACTOR * shortest)
    farthest = np.where(near_enough, found_depth, np.float32(FAR_UNSET)).min(axis=0)
    agrees = near_enough & (found_depth <= farthest * np.float32(1.0 + options.far_tolerance))
    flow_sum = np.zeros((count, 2), dtype=np.float32)
    agree_count = np.zeros(count, dtype=np.float32)
    for direction in range(len(HOLE_DIRECTIONS)):
        flow_sum += np.where(agrees[direction][:, None], found_flow[direction], np.float32(0.0))
        agree_count += agrees[direction]
    background = agree_count > 0
    background_flow = flow_sum / np.maximum(agree_count, np.float32(1.0))[:, None]

    hole_flow = np.where(crack[:, None], nearest_flow, np.where(background[:, None], background_flow, np.float32(0.0)))
    hole_kind = np.where(crack, FILL_CRACK, np.where(background, FILL_DISOCCLUSION, FILL_NOTHING)).astype(np.int8)
    flow = resolved.flow.copy()
    kind = np.zeros(resolved.covered.shape, dtype=np.int8)
    flow[hole_y, hole_x] = hole_flow
    kind[hole_y, hole_x] = hole_kind
    return flow, kind


def _mix(
    first: NDArray[np.float32], second: NDArray[np.float32], weight: NDArray[np.float32] | np.float32
) -> NDArray[np.float32]:
    return first * (np.float32(1.0) - weight) + second * weight


def _border_weight(x: NDArray[np.float32], y: NDArray[np.float32], height: int, width: int) -> NDArray[np.float32]:
    edge_x = np.minimum(x + np.float32(0.5), np.float32(width) - np.float32(0.5) - x)
    edge_y = np.minimum(y + np.float32(0.5), np.float32(height) - np.float32(0.5) - y)
    return np.clip(np.minimum(edge_x, edge_y) / np.float32(BORDER_FADE) + np.float32(BORDER_BIAS), 0.0, 1.0)


def hud_transparency(
    presented: NDArray[np.float32], scene: NDArray[np.float32], tolerance: float = HUD_TOLERANCE
) -> NDArray[np.float32]:
    """Smallest per-pixel HUD coverage that explains `presented` over `scene` with a HUD colour in [0, 1].

    Differences up to `tolerance` are the game's post-processing noise. A coverage close to 1 snaps to 1, since the
    bound of a saturated colour over a mid-tone scene falls a little short of an opaque element.
    """
    epsilon = np.float32(HUD_COLOUR_EPSILON)
    difference = presented - scene
    denoised = scene + np.sign(difference) * np.maximum(np.abs(difference) - np.float32(tolerance), np.float32(0.0))
    by_darkening = np.where(scene > epsilon, 1.0 - denoised / np.maximum(scene, epsilon), 0.0)
    by_lightening = np.where(scene < 1.0 - epsilon, (denoised - scene) / np.maximum(1.0 - scene, epsilon), 0.0)
    bound = np.clip(np.maximum(by_darkening, by_lightening).max(axis=-1), 0.0, 1.0).astype(np.float32)
    return (bound + (1.0 - bound) * _smoothstep(HUD_SNAP_LOW, HUD_SNAP_HIGH, bound)).astype(np.float32)


def compose_hud(
    generated: NDArray[np.float32],
    presented: NDArray[np.float32],
    scene: NDArray[np.float32],
    tolerance: float = HUD_TOLERANCE,
    deviation_cap: float | None = HUD_DEVIATION_CAP,
) -> NDArray[np.float32]:
    """Puts the HUD of `presented` over the `generated` scene; `scene` is the real current colour without HUD.

    With a `deviation_cap`, the generated scene seen through a translucent element differs from `scene` by at most
    that much per channel, scaled by the element's transparency.
    """
    coverage = hud_transparency(presented, scene, tolerance)
    weight = _smoothstep(HUD_MASK_LOW, HUD_MASK_HIGH, coverage)[..., None].astype(np.float32)
    deviation = generated - scene
    if deviation_cap is not None:
        deviation = np.clip(deviation, -deviation_cap, deviation_cap)
    with_hud = np.clip(presented + (np.float32(1.0) - coverage[..., None]) * deviation, 0.0, 1.0)
    return _mix(generated, with_hud, weight).astype(np.float32)


def _vignette_weight(x: NDArray[np.float32], y: NDArray[np.float32], vignette: float) -> NDArray[np.float32]:
    if vignette <= 0.0:
        return np.zeros(x.shape, dtype=np.float32)
    radius = np.hypot((x - np.float32(0.5)) * 2.0, (y - np.float32(0.5)) * 2.0)
    return _smoothstep(vignette, VIGNETTE_OUTER, radius).astype(np.float32)


def _surface_visibility(
    tap_depth: NDArray[np.float32], resolved_depth: NDArray[np.float32], covered: NDArray[np.bool_]
) -> NDArray[np.float32]:
    visible = 1.0 - _smoothstep(SURFACE_LOW, SURFACE_HIGH, _relative_difference(tap_depth, resolved_depth))
    return np.where(covered, visible, np.float32(1.0)).astype(np.float32)


def generate_frame(inputs: GeneratorInputs, options: GeneratorOptions) -> NDArray[np.float32]:
    """Interpolate pass on the resolved surfaces: float RGB of the frame at `options.t`, as the GPU would write it."""
    keys = scatter_keys(inputs, options)
    resolved = resolve_keys(keys, inputs.velocity, options)
    flow, kind = fill_holes(resolved, options)
    t = np.float32(options.t)
    height, width = kind.shape
    xs, ys = _pixel_grid(height, width)

    previous_x, previous_y = xs + t * flow[..., 0], ys + t * flow[..., 1]
    current_x, current_y = xs - (np.float32(1.0) - t) * flow[..., 0], ys - (np.float32(1.0) - t) * flow[..., 1]
    from_previous = _sample(inputs.previous, previous_x, previous_y)
    from_current = _sample(inputs.current, current_x, current_y)
    depth_previous = _nearest(inputs.depth_previous, previous_x, previous_y)
    depth_current = _nearest(inputs.depth_current, current_x, current_y)

    disagreement = _brightness_robust_disagreement(from_previous, from_current)
    visible_previous = _surface_visibility(depth_previous, resolved.depth, resolved.covered)
    visible_current = _surface_visibility(depth_current, resolved.depth, resolved.covered)
    visible = np.minimum(visible_previous, visible_current)
    fallback = (_smoothstep(options.consistency_low, options.consistency_high, disagreement) * visible)[..., None]
    occluded = _smoothstep(
        options.occlusion_low, options.occlusion_high, _relative_difference(depth_current, depth_previous)
    )
    nearer_weight = np.clip(2.0 * t, 0.0, 1.0)
    fallback_colour = _mix(from_previous, from_current, nearer_weight)
    weight_previous = ((np.float32(1.0) - t) * visible_previous)[..., None]
    weight_current = (t * visible_current)[..., None]
    weight_sum = weight_previous + weight_current
    blended = np.where(
        weight_sum > WEIGHT_SUM_FLOOR,
        (from_previous * weight_previous + from_current * weight_current)
        / np.maximum(weight_sum, np.float32(WEIGHT_SUM_FLOOR)),
        _mix(from_previous, from_current, t),
    )
    warped = _mix(blended, fallback_colour, (occluded * visible)[..., None])
    generated = _mix(warped, fallback_colour, fallback)

    depth_gap = (depth_current - depth_previous) / np.maximum(
        np.maximum(depth_current, depth_previous), np.float32(RELATIVE_FLOOR)
    )
    far_pick = np.where(depth_gap < 0.0, np.float32(1.0), np.float32(0.0))
    pick = _mix(
        np.clip(2.0 * t - 1.0, 0.0, 1.0) * np.ones(kind.shape, dtype=np.float32),
        far_pick,
        _smoothstep(SURFACE_LOW, SURFACE_HIGH, np.abs(depth_gap)),
    )
    generated = np.where(
        (kind == FILL_DISOCCLUSION)[..., None], _mix(from_previous, from_current, pick[..., None]), generated
    )
    generated = np.where((kind == FILL_NOTHING)[..., None], fallback_colour, generated)

    generated = _mix(from_current, generated, _border_weight(previous_x, previous_y, height, width)[..., None])
    generated = _mix(from_previous, generated, _border_weight(current_x, current_y, height, width)[..., None])

    expected = np.clip(inputs.current, 0.0, 1.0)
    position_x, position_y = (xs + np.float32(0.5)) / np.float32(width), (ys + np.float32(0.5)) / np.float32(height)
    nearer_real = inputs.previous if options.t < NEARER_REAL_SWITCH else expected
    shown = _mix(generated, nearer_real, _vignette_weight(position_x, position_y, options.vignette)[..., None])
    return compose_hud(shown, inputs.presented, expected, options.hud_tolerance)
