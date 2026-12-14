"""Unit tests of the HUD transparency estimate and composition on small synthetic frames."""

import numpy as np
from fgref.mvgen import (
    HUD_DEVIATION_CAP,
    HUD_TOLERANCE,
    GeneratorInputs,
    GeneratorOptions,
    compose_hud,
    generate_frame,
    hud_transparency,
)
from numpy.typing import NDArray

HEIGHT = 60
WIDTH = 80
DISC_CENTRE = (30, 25)
DISC_RADIUS = 12
DISC_ALPHA = 0.5
DISC_COLOUR = 0.95
SQUARE = (slice(5, 15), slice(55, 70))
SQUARE_COLOUR = np.array([0.9, 0.1, 0.1], np.float32)
BLACK_COLOUR = 0.02
ONE_BYTE_STEP = 1.0 / 255.0
GENERATED_SHIFT = 0.2
LARGE_SHIFT = 0.5
TRANSPARENCY_SLACK = 0.1
FAR_COLUMNS = 10
OPAQUE_BOUND = 0.04


def gradient_scene() -> NDArray[np.float32]:
    column = np.linspace(0.25, 0.75, WIDTH, dtype=np.float32)
    return np.repeat(np.tile(column, (HEIGHT, 1))[..., None], 3, axis=-1)


def disc_mask() -> NDArray[np.bool_]:
    rows, columns = np.mgrid[0:HEIGHT, 0:WIDTH]
    return np.hypot(rows - DISC_CENTRE[0], columns - DISC_CENTRE[1]) < DISC_RADIUS


def with_hud(scene: NDArray[np.float32]) -> NDArray[np.float32]:
    presented = scene.copy()
    disc = disc_mask()
    presented[disc] = (1 - DISC_ALPHA) * scene[disc] + DISC_ALPHA * np.float32(DISC_COLOUR)
    presented[SQUARE] = SQUARE_COLOUR
    return presented


def test_transparency_is_zero_without_a_hud() -> None:
    scene = gradient_scene()
    assert hud_transparency(scene, scene).max() == 0.0


def test_transparency_ignores_noise_below_the_tolerance() -> None:
    scene = gradient_scene()
    noisy = np.clip(scene + 0.9 * HUD_TOLERANCE, 0, 1)
    assert hud_transparency(noisy, scene).max() == 0.0


def test_transparency_of_a_translucent_disc_is_a_lower_bound_of_its_coverage() -> None:
    scene = gradient_scene()
    coverage = hud_transparency(with_hud(scene), scene)
    inside = disc_mask()
    assert coverage[inside].max() <= DISC_ALPHA + TRANSPARENCY_SLACK
    assert coverage[inside].mean() > DISC_ALPHA / 2
    assert coverage[:, :FAR_COLUMNS].max() == 0.0


def test_an_opaque_element_is_within_the_bound_of_the_presented_colour() -> None:
    scene = gradient_scene()
    presented = with_hud(scene)
    result = compose_hud(scene + GENERATED_SHIFT, presented, scene)
    assert np.abs(result[SQUARE] - presented[SQUARE]).max() <= OPAQUE_BOUND


def test_a_black_element_takes_the_presented_colour() -> None:
    scene = gradient_scene()
    presented = scene.copy()
    presented[SQUARE] = BLACK_COLOUR
    result = compose_hud(scene + GENERATED_SHIFT, presented, scene)
    assert np.abs(result[SQUARE] - presented[SQUARE]).max() <= ONE_BYTE_STEP


def test_pixels_without_a_hud_show_the_generated_scene() -> None:
    scene = gradient_scene()
    generated = np.clip(scene + GENERATED_SHIFT, 0, 1)
    result = compose_hud(generated, with_hud(scene), scene)
    assert np.array_equal(result[:, :FAR_COLUMNS], generated[:, :FAR_COLUMNS])


def test_at_the_end_of_the_gap_the_hud_equals_the_presented_frame() -> None:
    scene = gradient_scene()
    presented = with_hud(scene)
    result = compose_hud(scene, presented, scene)
    hud_area = np.abs(presented - scene).max(-1) > HUD_TOLERANCE
    assert np.abs(result - presented)[hud_area].max() <= ONE_BYTE_STEP


def test_the_deviation_under_a_translucent_element_is_capped() -> None:
    scene = gradient_scene()
    presented = with_hud(scene)
    generated = np.clip(scene + LARGE_SHIFT, 0, 1)
    capped = compose_hud(generated, presented, scene)
    uncapped = compose_hud(generated, presented, scene, deviation_cap=None)
    inside = disc_mask()
    capped_deviation = np.abs(capped - presented)[inside].max()
    assert capped_deviation <= HUD_DEVIATION_CAP + ONE_BYTE_STEP
    assert np.abs(uncapped - presented)[inside].max() > capped_deviation


def test_generate_frame_at_the_end_of_the_gap_shows_the_presented_hud() -> None:
    scene = gradient_scene()
    presented = with_hud(scene)
    still = GeneratorInputs(
        previous=scene,
        current=scene,
        presented=presented,
        velocity=np.zeros((HEIGHT, WIDTH, 2), dtype=np.float32),
        depth_previous=np.full((HEIGHT, WIDTH), 0.5, dtype=np.float32),
        depth_current=np.full((HEIGHT, WIDTH), 0.5, dtype=np.float32),
    )
    result = generate_frame(still, GeneratorOptions(t=1.0))
    hud_area = np.abs(presented - scene).max(-1) > HUD_TOLERANCE
    interior = np.zeros((HEIGHT, WIDTH), bool)
    interior[8:-8, 8:-8] = True
    assert np.abs(result - presented)[hud_area & interior].max() <= ONE_BYTE_STEP
