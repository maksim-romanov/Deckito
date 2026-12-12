"""Unit tests for triplets and metrics on a 24x32 fake source. Does not need recorded dumps."""

import dataclasses

import numpy as np
import pytest
from fake_source import SMALL_HEIGHT, SMALL_WIDTH, FakeSource
from fgquality import generators, metrics, quad
from fgquality.domain import Triplet

FRAME_INDEX = 3
BYTE_MAX = 255.0


def small_triplet() -> Triplet:
    return metrics.triplet_at(FakeSource(), FRAME_INDEX)


def test_make_triplet_has_the_frame_shapes() -> None:
    triplet = small_triplet()
    assert triplet.frame_index == FRAME_INDEX
    assert triplet.previous.shape == triplet.current.shape == triplet.truth.shape == (SMALL_HEIGHT, SMALL_WIDTH, 3)
    assert triplet.velocity.shape == triplet.naive_velocity.shape == (SMALL_HEIGHT, SMALL_WIDTH, 2)
    assert triplet.depth_previous.shape == triplet.truth_depth.shape == (SMALL_HEIGHT, SMALL_WIDTH)
    assert triplet.composed_valid.shape == (SMALL_HEIGHT, SMALL_WIDTH)
    assert triplet.presented.dtype == np.uint8


def test_make_triplet_takes_truth_and_endpoints_from_the_right_frames() -> None:
    source = FakeSource()
    triplet = metrics.triplet_at(source, FRAME_INDEX)
    assert (triplet.previous == source.frame(FRAME_INDEX - 1).hudless).all()
    assert (triplet.current == source.frame(FRAME_INDEX + 1).hudless).all()
    assert (triplet.truth == source.frame(FRAME_INDEX).hudless).all()
    assert (triplet.naive_velocity == 2.0 * source.frame(FRAME_INDEX + 1).velocity).all()


def test_composed_velocity_of_a_static_background_is_zero_and_valid() -> None:
    triplet = small_triplet()
    assert not triplet.velocity[:4].any()
    assert triplet.composed_valid[:4].all()


def test_regions_mark_the_block_silhouette() -> None:
    frame_regions = metrics.regions(small_triplet())
    assert frame_regions.edge.any()
    assert (frame_regions.near <= frame_regions.band).all()
    assert (frame_regions.edge <= frame_regions.near).all()
    assert frame_regions.valid.all()


def test_a_perfect_generated_frame_has_zero_error() -> None:
    triplet = small_triplet()
    perfect = np.rint(triplet.truth * BYTE_MAX).astype(np.uint8)
    scores, error = metrics.frame_metrics(triplet, perfect)
    for name in ("mae", "band_mae", "near_mae", "tol_band", "tol_all", "invented", "lost", "halo_area", "bad", "ghost"):
        assert scores[name] == 0.0, name
    assert not error.any()


def test_a_wrong_generated_frame_has_error() -> None:
    triplet = small_triplet()
    wrong = np.zeros((SMALL_HEIGHT, SMALL_WIDTH, 3), np.uint8)
    scores, _ = metrics.frame_metrics(triplet, wrong)
    assert scores["mae"] > 0.1
    assert scores["halo_area"] > 0.0


def test_temporal_term_is_the_mean_change_inside_the_mask() -> None:
    first = np.zeros((4, 4, 3), np.float16)
    second = np.ones((4, 4, 3), np.float16)
    mask = np.zeros((4, 4), bool)
    mask[1, 1] = True
    assert metrics.temporal_term(first, second, mask) == pytest.approx(1.0)
    assert np.isnan(metrics.temporal_term(first, second, np.zeros((4, 4), bool)))


def test_tolerant_error_ignores_a_one_pixel_shift() -> None:
    image = np.zeros((SMALL_HEIGHT, SMALL_WIDTH, 3), np.float32)
    image[:, 10] = 1.0
    shifted = np.roll(image, 1, axis=1)
    assert not metrics.tolerant_error(image, shifted).any()


def test_hud_mask_marks_pixels_where_the_swapchain_differs() -> None:
    triplet = small_triplet()
    assert not metrics.hud_mask(triplet).any()
    presented = triplet.presented.copy()
    presented[0, 0] = 0
    covered = metrics.hud_mask(dataclasses.replace(triplet, presented=presented))
    assert covered[0, 0]


def test_quad_triplet_takes_its_truth_from_the_requested_step() -> None:
    source = FakeSource()
    triplet = quad.quad_triplet(source, 2, 1)
    assert triplet.frame_index == 3
    assert (triplet.previous == source.frame(2).hudless).all()
    assert (triplet.current == source.frame(5).hudless).all()
    assert (triplet.truth == source.frame(3).hudless).all()
    assert triplet.velocity.shape == (SMALL_HEIGHT, SMALL_WIDTH, 2)


def test_quad_triplet_scores_zero_for_its_own_truth() -> None:
    triplet = quad.quad_triplet(FakeSource(), 2, 2)
    scores, _ = metrics.frame_metrics(triplet, np.rint(triplet.truth * BYTE_MAX).astype(np.uint8))
    assert scores["mae"] == 0.0


@pytest.mark.parametrize("name", list(generators.GENERATORS))
def test_every_builtin_generator_returns_a_frame_of_the_input_size(name: str) -> None:
    triplet = small_triplet()
    generated = generators.GENERATORS[name](
        triplet.previous,
        triplet.current,
        triplet.velocity,
        triplet.depth_previous,
        triplet.depth_current,
        triplet.presented,
    )
    assert generated.shape == (SMALL_HEIGHT, SMALL_WIDTH, 3)
    assert generated.dtype == np.uint8
