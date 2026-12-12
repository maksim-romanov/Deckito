"""Reference pipeline tests on synthetic scenes: flow accuracy, quality over averaging, HUD preservation.

It does not test real recordings or the GPU mirror.
"""

import numpy as np
import pytest
from fgref.flow import estimate_flow
from fgref.hud import static_mask
from fgref.metrics import endpoint_error, psnr
from fgref.pipeline import generate_frame
from fgref.synthetic import SceneSpec, make_triplet

CROP = 16


def test_flow_recovers_known_pan():
    triplet = make_triplet(SceneSpec(object_velocity=None))
    flow = estimate_flow(triplet.previous, triplet.current)
    assert endpoint_error(flow, triplet.flow, crop=CROP) < 0.1


def test_flow_handles_large_motion():
    spec = SceneSpec(background_velocity=(9.0, -5.0), object_velocity=(-14.0, 9.0))
    triplet = make_triplet(spec)
    flow = estimate_flow(triplet.previous, triplet.current)
    assert endpoint_error(flow, triplet.flow, crop=CROP) < 5.0


@pytest.mark.parametrize(
    "spec",
    [
        SceneSpec(object_velocity=None),
        SceneSpec(),
        SceneSpec(background_velocity=(9.0, -5.0), object_velocity=(-14.0, 9.0)),
    ],
)
def test_generated_frame_beats_average(spec):
    triplet = make_triplet(spec)
    generated = generate_frame(triplet.previous, triplet.current)
    average = 0.5 * (triplet.previous + triplet.current)
    assert psnr(generated, triplet.middle, crop=CROP) > psnr(average, triplet.middle, crop=CROP) + 2


def test_hud_is_preserved_exactly():
    triplet = make_triplet(SceneSpec(hud=True))
    generated = generate_frame(triplet.previous, triplet.current)
    inner = triplet.hud_mask & static_mask(triplet.previous, triplet.current)
    assert inner.any()
    assert np.allclose(generated[inner], triplet.middle[inner], atol=1e-6)


def test_identical_frames_are_returned_unchanged():
    triplet = make_triplet(SceneSpec(object_velocity=None, background_velocity=(0.0, 0.0)))
    generated = generate_frame(triplet.previous, triplet.previous)
    assert np.allclose(generated, triplet.previous, atol=1e-5)
