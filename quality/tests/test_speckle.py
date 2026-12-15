import numpy as np
from fgquality.speckle import speckle

SIZE = 32


def smooth_image() -> np.ndarray:
    ramp = np.linspace(0.2, 0.8, SIZE, dtype=np.float32)
    return np.repeat(np.tile(ramp, (SIZE, 1))[..., None], 3, axis=-1)


def test_a_smooth_frame_has_no_speckle() -> None:
    image = smooth_image()
    assert speckle(image, image) == 0.0


def test_one_isolated_dot_is_counted_once() -> None:
    truth = smooth_image()
    generated = truth.copy()
    generated[10, 10] = 0.0
    assert speckle(truth, generated) == 1 / (SIZE * SIZE)


def test_a_dot_that_is_also_in_the_real_frame_is_not_counted() -> None:
    truth = smooth_image()
    truth[10, 10] = 0.0
    assert speckle(truth, truth.copy()) == 0.0


def test_a_blurred_frame_is_not_speckle() -> None:
    truth = smooth_image()
    truth[::2] = 0.1
    blurred = np.full_like(truth, truth.mean())
    assert speckle(truth, blurred) == 0.0
