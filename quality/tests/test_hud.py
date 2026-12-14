"""Unit tests for the HUD scoring and the threshold variant in hud.py on synthetic images; no dumps needed."""

import numpy as np
import pytest
from fgquality import hud

HEIGHT = 60
WIDTH = 80
SQUARE = (slice(5, 15), slice(55, 70))
SQUARE_COLOUR = 0.9
GENERATED_SHIFT = 0.2
SEARCHED_COLUMNS = 10


def gradient_scene() -> np.ndarray:
    column = np.linspace(0.25, 0.75, WIDTH, dtype=np.float32)
    return np.repeat(np.tile(column, (HEIGHT, 1))[..., None], 3, axis=-1)


def with_square(scene: np.ndarray) -> np.ndarray:
    presented = scene.copy()
    presented[SQUARE] = SQUARE_COLOUR
    return presented


def test_threshold_cutout_takes_presented_only_where_it_differs() -> None:
    scene = gradient_scene()
    presented = with_square(scene)
    generated = np.clip(scene + GENERATED_SHIFT, 0, 1)
    result = hud.threshold_cutout(generated, presented, scene)
    assert np.array_equal(result[SQUARE], presented[SQUARE])
    assert np.array_equal(result[0, :SEARCHED_COLUMNS], generated[0, :SEARCHED_COLUMNS])


def test_region_score_is_perfect_for_a_perfect_variant_and_an_error_for_a_tiny_region() -> None:
    scene = gradient_scene()
    everywhere = np.ones((HEIGHT, WIDTH), bool)
    score = hud.region_score(scene, scene, everywhere)
    assert score is not None
    assert score.mean_absolute_error == 0.0
    assert score.psnr == pytest.approx(100.0)
    tiny = np.zeros((HEIGHT, WIDTH), bool)
    tiny[0, 0] = True
    with pytest.raises(hud.EmptyRegionError):
        hud.region_score(scene, scene, tiny)
