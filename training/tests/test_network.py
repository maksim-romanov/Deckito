import numpy as np
import torch
from fgquality.blend_data import FEATURE_CHANNELS, FEATURE_STRIDE
from fgquality.blend_weights import parse, serialize
from fgtrain.network import GENERATED_INDEX, BlendNetwork

SIZE = 32


def make_inputs() -> tuple[torch.Tensor, torch.Tensor]:
    generator = torch.Generator().manual_seed(0)
    features = torch.rand(2, FEATURE_CHANNELS, SIZE // FEATURE_STRIDE, SIZE // FEATURE_STRIDE, generator=generator)
    candidates = torch.rand(2, 3, 3, SIZE, SIZE, generator=generator)
    return features, candidates


def test_a_new_network_returns_almost_exactly_the_generated_candidate() -> None:
    features, candidates = make_inputs()
    blended = BlendNetwork().generate(features, candidates)
    generated = candidates[:, GENERATED_INDEX]
    assert (blended - generated).abs().max() < 0.1


def test_weights_sum_to_one_per_pixel() -> None:
    features, _ = make_inputs()
    candidates = torch.ones(2, 3, 3, SIZE, SIZE)
    network = BlendNetwork()
    torch.nn.init.normal_(network.convolutions[-1].weight)
    assert torch.allclose(network.generate(features, candidates), torch.ones(2, 3, SIZE, SIZE), atol=1e-5)


def test_exported_weights_reproduce_the_network_in_half_precision() -> None:
    features, _ = make_inputs()
    network = BlendNetwork()
    for convolution in network.convolutions:
        torch.nn.init.normal_(convolution.weight, std=0.2)
    restored = BlendNetwork()
    restored.load_weights(parse(serialize(network.to_weights())))
    assert torch.allclose(network(features), restored(features), atol=0.05)


def test_kernel_layout_is_output_tap_input() -> None:
    network = BlendNetwork()
    kernel = network.to_weights().layers[0].kernel
    first = network.convolutions[0].weight.detach().numpy()
    np.testing.assert_allclose(kernel[3, 1, 2, 5], first[3, 5, 1, 2], atol=1e-3)
