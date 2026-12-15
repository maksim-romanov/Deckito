"""Masks of what a player watches closely, and the generated-frame error inside them.

The hero's outline is found from depth alone (the nearest surface in the lower centre of the frame); thin vertical
objects (poles, fence boards, wires) from luma steps across columns. Pure functions on arrays: it does not read dumps
or run a generator, and the hero mask is a heuristic that a close bush or horse can fool.
"""

from dataclasses import dataclass

import numpy as np
from numpy.typing import NDArray

from fgquality.imaging import box_any, luma_rec601
from fgquality.metrics import tolerant_error

HERO_WINDOW_LEFT = 0.2
HERO_WINDOW_RIGHT = 0.8
HERO_WINDOW_TOP = 0.3
HERO_WINDOW_BOTTOM = 0.9
HERO_SEED_QUANTILE = 0.995
HERO_DEPTH_TOLERANCE = 0.15
HERO_RING_RADIUS = 6
VERTICAL_STEP = 0.08
VERTICAL_RATIO = 2.0
VERTICAL_DILATION = 3
VERTICAL_RUN_ROWS = 15
VERTICAL_RUN_MINIMUM = 12


@dataclass(frozen=True, slots=True, kw_only=True)
class SubjectErrors:
    """Mean shift-tolerant error (0 = identical, 1 = opposite) inside each mask and the share of the frame it covers."""

    hero_ring: float
    hero_ring_area: float
    vertical_edges: float
    vertical_edges_area: float


def hero_mask(depth: NDArray[np.float32]) -> NDArray[np.bool_]:
    """Pixels within HERO_DEPTH_TOLERANCE of the nearest depth in the lower-centre window (reverse-Z depth).

    The window stops above the bottom edge, where foreground grass is nearer than the hero.
    """
    height, width = depth.shape
    rows = slice(int(HERO_WINDOW_TOP * height), int(HERO_WINDOW_BOTTOM * height))
    columns = slice(int(HERO_WINDOW_LEFT * width), int(HERO_WINDOW_RIGHT * width))
    window = depth[rows, columns]
    nearest = float(np.quantile(window, HERO_SEED_QUANTILE))
    mask = np.zeros(depth.shape, bool)
    mask[rows, columns] = np.abs(window - nearest) <= HERO_DEPTH_TOLERANCE * nearest
    return mask


def hero_ring(depth: NDArray[np.float32]) -> NDArray[np.bool_]:
    """A band of HERO_RING_RADIUS pixels on both sides of the hero mask's outline."""
    mask = hero_mask(depth)
    return box_any(mask, HERO_RING_RADIUS) & box_any(~mask, HERO_RING_RADIUS)


def vertical_edges(image: NDArray[np.float32]) -> NDArray[np.bool_]:
    """Pixels next to a luma step across columns that is stronger than the step across rows and lasts several rows."""
    luma = luma_rec601(image)
    across = np.zeros_like(luma)
    along = np.zeros_like(luma)
    across[:, 1:] = np.abs(np.diff(luma, axis=1))
    along[1:] = np.abs(np.diff(luma, axis=0))
    steps = ((across > VERTICAL_STEP) & (across > VERTICAL_RATIO * along)).astype(np.int32)
    summed = np.pad(np.cumsum(steps, axis=0), ((1, 0), (0, 0)))
    window = summed[VERTICAL_RUN_ROWS:] - summed[:-VERTICAL_RUN_ROWS]
    long_runs = np.zeros(steps.shape, bool)
    long_runs[VERTICAL_RUN_ROWS // 2 : VERTICAL_RUN_ROWS // 2 + window.shape[0]] = window >= VERTICAL_RUN_MINIMUM
    return box_any(long_runs & steps.astype(bool), VERTICAL_DILATION)


def _mean_inside(error: NDArray[np.float32], mask: NDArray[np.bool_]) -> float:
    return float(error[mask].mean()) if mask.any() else float("nan")


def subject_errors(
    truth: NDArray[np.float32],
    generated: NDArray[np.float32],
    truth_depth: NDArray[np.float32],
    valid: NDArray[np.bool_],
) -> SubjectErrors:
    """Error of the `generated` frame against the `truth` inside the hero ring and the vertical edges, HUD excluded."""
    error = 0.5 * (tolerant_error(generated, truth) + tolerant_error(truth, generated))
    ring = hero_ring(truth_depth) & valid
    edges = vertical_edges(truth) & valid
    return SubjectErrors(
        hero_ring=_mean_inside(error, ring),
        hero_ring_area=float(ring.mean()),
        vertical_edges=_mean_inside(error, edges),
        vertical_edges_area=float(edges.mean()),
    )
