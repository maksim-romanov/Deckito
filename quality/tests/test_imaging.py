"""Unit tests for the array math in imaging.py on tiny images."""

import numpy as np
import pytest
from fgquality import imaging

HEIGHT = 6
WIDTH = 8


def ramp() -> np.ndarray:
    return np.arange(HEIGHT * WIDTH * 3, dtype=np.float32).reshape(HEIGHT, WIDTH, 3)


def test_grid_has_the_image_shape_and_pixel_coordinates() -> None:
    rows, columns = imaging.grid(HEIGHT, WIDTH)
    assert rows.shape == columns.shape == (HEIGHT, WIDTH)
    assert rows.dtype == np.float32
    assert rows[3, 5] == 3
    assert columns[3, 5] == 5


def test_grid_is_cached_per_size() -> None:
    assert imaging.grid(HEIGHT, WIDTH) is imaging.grid(HEIGHT, WIDTH)
    assert imaging.grid(HEIGHT + 1, WIDTH)[0].shape == (HEIGHT + 1, WIDTH)


def test_bilinear_at_integer_coordinates_returns_the_image() -> None:
    image = ramp()
    rows, columns = imaging.grid(HEIGHT, WIDTH)
    sampled = imaging.bilinear(image, columns[:-1, :-1], rows[:-1, :-1])
    assert sampled == pytest.approx(image[:-1, :-1])


def test_bilinear_halfway_between_two_pixels_is_their_mean() -> None:
    image = np.zeros((HEIGHT, WIDTH), np.float32)
    image[:, 3] = 1.0
    sampled = imaging.bilinear(image, np.full((1, 1), 2.5, np.float32), np.full((1, 1), 2.0, np.float32))
    assert float(sampled[0, 0]) == pytest.approx(0.5)


def test_bilinear_clamps_outside_the_image() -> None:
    image = ramp()
    far = np.full((1, 1), 100.0, np.float32)
    assert imaging.bilinear(image, far, far)[0, 0] == pytest.approx(image[-1, -1], abs=0.1)


def test_nearest_rounds_to_the_closest_pixel_and_clamps() -> None:
    image = ramp()
    sample_x = np.array([[2.4, 2.6, -5.0]], np.float32)
    sample_y = np.array([[1.0, 1.0, 99.0]], np.float32)
    sampled = imaging.nearest(image, sample_x, sample_y)
    assert (sampled[0, 0] == image[1, 2]).all()
    assert (sampled[0, 1] == image[1, 3]).all()
    assert (sampled[0, 2] == image[HEIGHT - 1, 0]).all()


def test_box_any_grows_a_pixel_into_a_square() -> None:
    mask = np.zeros((HEIGHT, WIDTH), bool)
    mask[3, 4] = True
    assert int(imaging.box_any(mask, 1).sum()) == 9


def test_maxpool_spreads_the_maximum() -> None:
    image = np.zeros((HEIGHT, WIDTH), np.float32)
    image[3, 4] = 1.0
    pooled = imaging.maxpool(image, 1)
    assert int((pooled == 1.0).sum()) == 9


def test_luma_of_a_grey_image_is_the_grey_level() -> None:
    grey = np.full((2, 2, 3), 0.5, np.float32)
    assert imaging.luma_rec601(grey) == pytest.approx(0.5)
    assert imaging.luma_rec709(grey) == pytest.approx(0.5)
    assert imaging.luma_rec709(np.full((2, 2, 3), 255, np.uint8)) == pytest.approx(1.0)


def test_sobel_is_zero_on_a_flat_image() -> None:
    assert not imaging.sobel(np.full((HEIGHT, WIDTH), 0.3, np.float32)).any()
