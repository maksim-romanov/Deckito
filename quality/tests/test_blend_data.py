import numpy as np
import pytest
from fgquality.blend_data import (
    FEATURE_CHANNELS,
    FEATURE_STRIDE,
    KIND_PALETTE,
    BlendExample,
    BlendSplit,
    Span,
    blend_features,
    box_downsample,
    burst_spans,
    decode_hole_kinds,
    flip_example,
    load_example,
    save_example,
)

HEIGHT = 16
WIDTH = 24


def make_example() -> BlendExample:
    generator = np.random.default_rng(1)
    candidates = generator.integers(0, 256, size=(3, HEIGHT, WIDTH, 3), dtype=np.uint8)
    flow = generator.normal(scale=10.0, size=(HEIGHT, WIDTH, 2)).astype(np.float32)
    kinds = np.zeros((HEIGHT, WIDTH, 3), np.float32)
    state = generator.random((HEIGHT, WIDTH, 2)).astype(np.float32)
    return BlendExample(
        run="run",
        span=Span(previous=0, current=2, truth=1),
        candidates=candidates,
        features=blend_features(candidates, flow, kinds, state, 0.5),
        truth=generator.integers(0, 256, size=(HEIGHT, WIDTH, 3), dtype=np.uint8),
        subjects=generator.random((HEIGHT, WIDTH)) > 0.5,
    )


def test_split_rejects_a_run_in_two_roles() -> None:
    with pytest.raises(ValueError, match="more than one role"):
        BlendSplit(train=("a",), validation=("a",), test=("b",))


def test_features_have_one_cell_per_block() -> None:
    example = make_example()
    assert example.features.shape == (HEIGHT // FEATURE_STRIDE, WIDTH // FEATURE_STRIDE, FEATURE_CHANNELS)


def test_box_downsample_is_the_block_mean() -> None:
    image = np.arange(HEIGHT * WIDTH, dtype=np.float32).reshape(HEIGHT, WIDTH, 1)
    block = image[:FEATURE_STRIDE, :FEATURE_STRIDE].mean()
    assert box_downsample(image)[0, 0, 0] == pytest.approx(block)


def test_hole_kinds_decode_from_their_debug_colours() -> None:
    debug = (KIND_PALETTE * 255).round().astype(np.uint8).reshape(1, 4, 3)
    decoded = decode_hole_kinds(debug)[0]
    np.testing.assert_array_equal(decoded, [[0, 0, 0], [1, 0, 0], [0, 1, 0], [0, 0, 1]])


def test_horizontal_flip_mirrors_images_and_negates_flow_x() -> None:
    example = make_example()
    flipped = flip_example(example, horizontal=True, vertical=False)
    np.testing.assert_array_equal(flipped.truth, example.truth[:, ::-1])
    np.testing.assert_array_equal(flipped.subjects, example.subjects[:, ::-1])
    np.testing.assert_array_equal(flipped.candidates, example.candidates[:, :, ::-1])
    np.testing.assert_array_equal(flipped.features[..., 11], -example.features[:, ::-1, 11])
    np.testing.assert_array_equal(flipped.features[..., 12], example.features[:, ::-1, 12])


def test_vertical_flip_negates_flow_y_only() -> None:
    example = make_example()
    flipped = flip_example(example, horizontal=False, vertical=True)
    np.testing.assert_array_equal(flipped.features[..., 12], -example.features[::-1, :, 12])
    np.testing.assert_array_equal(flipped.features[..., 11], example.features[::-1, :, 11])


def test_no_flip_returns_the_same_content() -> None:
    example = make_example()
    same = flip_example(example, horizontal=False, vertical=False)
    np.testing.assert_array_equal(same.features, example.features)


def test_cache_round_trip(tmp_path) -> None:
    example = make_example()
    restored = load_example(save_example(example, tmp_path))
    assert (restored.run, restored.span) == (example.run, example.span)
    np.testing.assert_array_equal(restored.candidates, example.candidates)
    np.testing.assert_array_equal(restored.features, example.features)
    np.testing.assert_array_equal(restored.truth, example.truth)
    np.testing.assert_array_equal(restored.subjects, example.subjects)


def test_a_burst_supplies_two_halves_and_one_third_and_two_thirds() -> None:
    moments = sorted(span.t for span in burst_spans(10))
    assert moments == pytest.approx([1 / 3, 0.5, 0.5, 2 / 3])


def test_every_span_stays_inside_its_burst() -> None:
    for span in burst_spans(10):
        assert 10 <= span.previous < span.truth < span.current <= 13


def test_the_moment_is_the_last_feature_channel() -> None:
    example = make_example()
    assert np.all(example.features[..., 18] == np.float16(0.5))
