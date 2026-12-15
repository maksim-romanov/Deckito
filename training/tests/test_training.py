import random

import numpy as np
import torch
from fgquality.blend_data import FEATURE_STRIDE, BlendExample, Span, blend_features
from fgtrain.data import CropSampler
from fgtrain.network import BlendNetwork
from fgtrain.train import TrainingConfig, train

HEIGHT = 64
WIDTH = 96


def make_example(seed: int) -> BlendExample:
    generator = np.random.default_rng(seed)
    truth = generator.integers(0, 256, size=(HEIGHT, WIDTH, 3), dtype=np.uint8)
    noisy = np.clip(truth + generator.normal(scale=40.0, size=truth.shape), 0, 255).astype(np.uint8)
    candidates = np.stack([noisy, truth, noisy])
    flow = np.zeros((HEIGHT, WIDTH, 2), np.float32)
    kinds = np.zeros((HEIGHT, WIDTH, 3), np.float32)
    state = np.zeros((HEIGHT, WIDTH, 2), np.float32)
    return BlendExample(
        run="synthetic",
        span=Span(previous=0, current=2, truth=1),
        candidates=candidates,
        features=blend_features(candidates, flow, kinds, state, 0.5),
        truth=truth,
        subjects=np.ones((HEIGHT, WIDTH), bool),
    )


def test_sampler_returns_aligned_crops_of_the_requested_size() -> None:
    sampler = CropSampler(examples=[make_example(0)], size=32, generator=random.Random(0))
    batch = sampler.batch(3)
    assert batch.truth.shape == (3, 3, 32, 32)
    assert batch.candidates.shape == (3, 3, 3, 32, 32)
    assert batch.features.shape[-2:] == (32 // FEATURE_STRIDE, 32 // FEATURE_STRIDE)


def test_training_finds_the_clean_candidate_when_one_is_exact() -> None:
    examples = [make_example(seed) for seed in range(4)]
    config = TrainingConfig(epochs=6, steps_per_epoch=20, batch_size=4, crop_size=32, learning_rate=5e-3, seed=0)
    network = train(BlendNetwork(), examples[:3], examples[3:], config)
    device = next(network.parameters()).device
    sampler = CropSampler(examples=examples[3:], size=64, generator=random.Random(1))
    batch = sampler.batch(1).to(device)
    with torch.no_grad():
        trained = (network.generate(batch.features, batch.candidates) - batch.truth).abs().mean()
    baseline = (batch.candidates[:, 2] - batch.truth).abs().mean()
    assert trained < baseline
