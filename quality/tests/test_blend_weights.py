import numpy as np
import pytest
from fgquality.blend_weights import HEADER, MAGIC, VERSION, BlendWeights, ConvolutionLayer, parse, serialize


def make_weights() -> BlendWeights:
    generator = np.random.default_rng(0)
    shapes = [(16, 18), (16, 16), (3, 16)]
    return BlendWeights(
        layers=tuple(
            ConvolutionLayer(
                kernel=generator.normal(size=(outputs, 3, 3, inputs)).astype(np.float16),
                bias=generator.normal(size=outputs).astype(np.float16),
            )
            for outputs, inputs in shapes
        )
    )


def test_round_trip_keeps_every_value() -> None:
    weights = make_weights()
    parsed = parse(serialize(weights))
    assert len(parsed.layers) == len(weights.layers)
    for original, restored in zip(weights.layers, parsed.layers, strict=True):
        np.testing.assert_array_equal(original.kernel, restored.kernel)
        np.testing.assert_array_equal(original.bias, restored.bias)


def test_kernel_is_stored_output_major_then_tap_then_input() -> None:
    kernel = np.arange(2 * 9 * 3, dtype=np.float16).reshape(2, 3, 3, 3)
    data = serialize(BlendWeights(layers=(ConvolutionLayer(kernel=kernel, bias=np.zeros(2, np.float16)),)))
    stored = np.frombuffer(data, dtype="<f2", offset=HEADER.size + 8, count=kernel.size)
    np.testing.assert_array_equal(stored, np.arange(kernel.size, dtype=np.float16))


@pytest.mark.parametrize("damage", ["magic", "version", "short", "trailing"])
def test_damaged_files_are_rejected(damage: str) -> None:
    data = serialize(make_weights())
    broken = {
        "magic": b"XXXX" + data[len(MAGIC) :],
        "version": data[:4] + (VERSION + 1).to_bytes(4, "little") + data[8:],
        "short": data[:-2],
        "trailing": data + b"\0",
    }[damage]
    with pytest.raises(ValueError, match=r"weights|unsupported"):
        parse(broken)


def test_layer_rejects_a_bias_of_the_wrong_length() -> None:
    with pytest.raises(ValueError, match="3x3 layer"):
        ConvolutionLayer(kernel=np.zeros((4, 3, 3, 2), np.float16), bias=np.zeros(3, np.float16))
