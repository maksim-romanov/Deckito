"""Unit tests for the hero-outline and vertical-edge masks on small synthetic frames."""

import numpy as np
from fgquality import subjects

HEIGHT = 100
WIDTH = 160
FAR_DEPTH = 0.1
HERO_DEPTH = 0.9
HERO_ROWS = slice(50, 88)
HERO_COLUMNS = slice(60, 100)
POLE_COLUMN = 20


def scene_depth() -> np.ndarray:
    depth = np.full((HEIGHT, WIDTH), FAR_DEPTH, np.float32)
    depth[HERO_ROWS, HERO_COLUMNS] = HERO_DEPTH
    return depth


def test_the_hero_is_the_nearest_surface_in_the_lower_centre() -> None:
    mask = subjects.hero_mask(scene_depth())
    assert mask[HERO_ROWS, HERO_COLUMNS].all()
    assert mask.sum() == (HERO_ROWS.stop - HERO_ROWS.start) * (HERO_COLUMNS.stop - HERO_COLUMNS.start)


def test_a_near_surface_outside_the_window_is_not_the_hero() -> None:
    depth = scene_depth()
    depth[:20, :20] = 1.0
    assert not subjects.hero_mask(depth)[:20, :20].any()


def test_the_ring_lies_on_both_sides_of_the_outline_and_not_inside_or_far_away() -> None:
    ring = subjects.hero_ring(scene_depth())
    assert ring[70, HERO_COLUMNS.start]
    assert ring[70, HERO_COLUMNS.start - 3]
    assert not ring[70, 80]
    assert not ring[10, 10]


def test_a_vertical_step_is_a_vertical_edge_and_a_horizontal_one_is_not() -> None:
    image = np.zeros((HEIGHT, WIDTH, 3), np.float32)
    image[:, POLE_COLUMN:] = 1.0
    assert subjects.vertical_edges(image)[50, POLE_COLUMN]
    assert not subjects.vertical_edges(image)[50, 100]
    assert not subjects.vertical_edges(image.transpose(1, 0, 2).copy())[POLE_COLUMN, 50]


def test_identical_frames_have_no_error_and_a_lost_or_moved_pole_does() -> None:
    truth = np.zeros((HEIGHT, WIDTH, 3), np.float32)
    truth[:, POLE_COLUMN : POLE_COLUMN + 2] = 1.0
    valid = np.ones((HEIGHT, WIDTH), bool)
    same = subjects.subject_errors(truth, truth, scene_depth(), valid)
    assert same.vertical_edges == 0.0
    assert same.hero_ring == 0.0
    lost = subjects.subject_errors(truth, np.zeros_like(truth), scene_depth(), valid)
    assert lost.vertical_edges > 0.1
    moved = np.roll(truth, 10, axis=1)
    assert subjects.subject_errors(truth, moved, scene_depth(), valid).vertical_edges > 0.1


def test_masks_cover_a_share_of_the_frame_and_hud_is_excluded() -> None:
    truth = np.zeros((HEIGHT, WIDTH, 3), np.float32)
    truth[:, POLE_COLUMN:] = 1.0
    valid = np.ones((HEIGHT, WIDTH), bool)
    covered = subjects.subject_errors(truth, truth, scene_depth(), valid)
    assert 0.0 < covered.hero_ring_area < 1.0
    assert 0.0 < covered.vertical_edges_area < 1.0
    hidden = subjects.subject_errors(truth, truth, scene_depth(), np.zeros_like(valid))
    assert np.isnan(hidden.hero_ring)
    assert hidden.vertical_edges_area == 0.0
