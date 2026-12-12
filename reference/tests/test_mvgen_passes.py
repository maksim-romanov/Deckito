"""Unit tests of the numpy mirror of the scatter, resolve and interpolate passes on tiny synthetic frames."""

import numpy as np
from fgref.mvgen import (
    DEPTH_LOG2_RANGE,
    INDEX_BITS,
    INDEX_MASK,
    GeneratorInputs,
    GeneratorOptions,
    _decode_depth,
    generate_frame,
    resolve_keys,
    scatter_keys,
)
from numpy.typing import NDArray

HEIGHT, WIDTH = 12, 16
NEAR_DEPTH, FAR_DEPTH = 0.5, 0.1
INTERIOR = (slice(4, -4), slice(4, -4))


def _inputs(
    *,
    previous: NDArray[np.float32] | None = None,
    current: NDArray[np.float32] | None = None,
    velocity: NDArray[np.float32] | None = None,
    depth: NDArray[np.float32] | None = None,
) -> GeneratorInputs:
    generator = np.random.default_rng(0)
    current = generator.random((HEIGHT, WIDTH, 3), dtype=np.float32) if current is None else current
    depth = np.full((HEIGHT, WIDTH), NEAR_DEPTH, dtype=np.float32) if depth is None else depth
    return GeneratorInputs(
        previous=current if previous is None else previous,
        current=current,
        presented=current,
        velocity=np.zeros((HEIGHT, WIDTH, 2), dtype=np.float32) if velocity is None else velocity,
        depth_previous=depth,
        depth_current=depth,
    )


def _collision(*, left_depth: float, right_depth: float) -> NDArray[np.uint32]:
    """Pixel (2, 2) moves one pixel right onto the static pixel (3, 2); returns the keys."""
    depth = np.full((HEIGHT, WIDTH), NEAR_DEPTH, dtype=np.float32)
    depth[2, 2], depth[2, 3] = left_depth, right_depth
    velocity = np.zeros((HEIGHT, WIDTH, 2), dtype=np.float32)
    velocity[2, 2, 0] = 2.0
    flat = np.full((HEIGHT, WIDTH, 3), 0.5, dtype=np.float32)
    return scatter_keys(_inputs(current=flat, velocity=velocity, depth=depth), GeneratorOptions())


def test_key_packs_source_index_and_depth_that_decodes_back() -> None:
    keys = _collision(left_depth=NEAR_DEPTH, right_depth=FAR_DEPTH)
    key = keys[2, 3]
    assert (int(key) & INDEX_MASK) == 2 * WIDTH + 2 + 1
    decoded = float(_decode_depth(np.array([key], dtype=np.uint32))[0])
    assert abs(np.log2(decoded / NEAR_DEPTH)) <= DEPTH_LOG2_RANGE / (1 << (32 - INDEX_BITS))


def test_nearest_surface_wins_a_collision() -> None:
    moving_nearer = _collision(left_depth=NEAR_DEPTH, right_depth=FAR_DEPTH)
    static_nearer = _collision(left_depth=FAR_DEPTH, right_depth=NEAR_DEPTH)
    assert (int(moving_nearer[2, 3]) & INDEX_MASK) == 2 * WIDTH + 2 + 1
    assert (int(static_nearer[2, 3]) & INDEX_MASK) == 2 * WIDTH + 3 + 1
    assert moving_nearer[2, 2] == 0


def test_resolve_removes_a_background_pixel_leaked_between_nearer_ones() -> None:
    depth = np.full((HEIGHT, WIDTH), NEAR_DEPTH, dtype=np.float32)
    depth[6, 8] = FAR_DEPTH
    inputs = _inputs(depth=depth)
    options = GeneratorOptions()
    resolved = resolve_keys(scatter_keys(inputs, options), inputs.velocity, options)
    assert not resolved.covered[6, 8]
    assert resolved.covered.sum() == HEIGHT * WIDTH - 1


def test_scatter_of_a_static_scene_is_the_identity() -> None:
    inputs = _inputs()
    options = GeneratorOptions()
    keys = scatter_keys(inputs, options)
    assert np.array_equal(keys.ravel() & INDEX_MASK, np.arange(1, HEIGHT * WIDTH + 1))
    resolved = resolve_keys(keys, inputs.velocity, options)
    assert resolved.covered.all()
    assert not resolved.flow.any()
    assert np.allclose(generate_frame(inputs, options), inputs.current, atol=1e-6)


def test_zero_flow_returns_the_blend_of_the_two_frames() -> None:
    generator = np.random.default_rng(1)
    current = generator.random((HEIGHT, WIDTH, 3), dtype=np.float32) * 0.5
    previous = current + np.float32(0.01)
    options = GeneratorOptions(t=0.25)
    generated = generate_frame(_inputs(previous=previous, current=current), options)
    expected = 0.75 * previous + 0.25 * current
    assert np.allclose(generated[INTERIOR], expected[INTERIOR], atol=1e-6)
