"""Trains the blend network on cached examples and writes its weights.

  uv run --package fgtrain fg-train-blend --output data/blend/weights/rdr2.bin [--epochs 40] [--final]

Validation runs choose the best epoch. The test runs are read once, only with `--final`, after the settings are fixed
(docs/BENCHMARKS.md, rule 1). It does not build the cache (`fg-blend-cache`).
"""

import argparse
import copy
import random
from collections.abc import Sequence
from dataclasses import dataclass
from pathlib import Path

import torch
from fgquality.blend_data import DEFAULT_SPLIT, BlendExample, cached_examples
from fgquality.blend_weights import parse, serialize
from fgquality.dumps import REPOSITORY_ROOT
from torch.optim.swa_utils import AveragedModel, get_ema_multi_avg_fn

from fgtrain.data import CropSampler, to_batch
from fgtrain.evaluate import compare_runs, format_comparison
from fgtrain.losses import blend_loss
from fgtrain.network import BlendNetwork

DEFAULT_OUTPUT = REPOSITORY_ROOT / "data" / "blend" / "weights" / "blend.bin"
FINAL_LEARNING_RATE = 1e-5
WEIGHT_DECAY = 1e-4
WARMUP_FACTOR = 0.1


@dataclass(frozen=True, slots=True, kw_only=True)
class TrainingConfig:
    epochs: int
    steps_per_epoch: int
    batch_size: int
    crop_size: int
    learning_rate: float
    seed: int
    warmup_epochs: int = 2
    ema_decay: float = 0.99
    gradient_clip: float = 1.0


def pick_device() -> torch.device:
    return torch.device("mps" if torch.backends.mps.is_available() else "cpu")


def validation_loss(network: BlendNetwork, examples: Sequence[BlendExample], device: torch.device) -> float:
    """Mean loss over whole validation frames, one at a time."""
    network.eval()
    total = 0.0
    with torch.no_grad():
        for example in examples:
            batch = to_batch([example]).to(device)
            total += blend_loss(
                network.generate(batch.features, batch.candidates), batch.truth, batch.features, batch.subjects
            ).item()
    return total / len(examples)


def train(
    network: BlendNetwork,
    training: Sequence[BlendExample],
    validation: Sequence[BlendExample],
    config: TrainingConfig,
) -> BlendNetwork:
    """Returns a copy of the network at its best validation epoch."""
    device = pick_device()
    network.to(device)
    torch.manual_seed(config.seed)
    sampler = CropSampler(examples=training, size=config.crop_size, generator=random.Random(config.seed))
    optimizer = torch.optim.AdamW(network.parameters(), lr=config.learning_rate, weight_decay=WEIGHT_DECAY)
    warmup = torch.optim.lr_scheduler.LinearLR(optimizer, start_factor=WARMUP_FACTOR, total_iters=config.warmup_epochs)
    decay = torch.optim.lr_scheduler.CosineAnnealingLR(
        optimizer, T_max=config.epochs - config.warmup_epochs, eta_min=FINAL_LEARNING_RATE
    )
    schedule = torch.optim.lr_scheduler.SequentialLR(optimizer, [warmup, decay], milestones=[config.warmup_epochs])
    average = AveragedModel(network, multi_avg_fn=get_ema_multi_avg_fn(config.ema_decay))
    best_loss = validation_loss(network, validation, device)
    best = copy.deepcopy(network)
    print(f"epoch 0 validation loss {best_loss:.5f} (the generator's own frame)")
    for epoch in range(1, config.epochs + 1):
        network.train()
        running = 0.0
        for _ in range(config.steps_per_epoch):
            batch = sampler.batch(config.batch_size).to(device)
            loss = blend_loss(
                network.generate(batch.features, batch.candidates), batch.truth, batch.features, batch.subjects
            )
            optimizer.zero_grad()
            loss.backward()
            torch.nn.utils.clip_grad_norm_(network.parameters(), config.gradient_clip)
            optimizer.step()
            average.update_parameters(network)
            running += loss.item()
        schedule.step()
        held_out = validation_loss(average.module, validation, device)
        marker = ""
        if held_out < best_loss:
            best_loss, best, marker = held_out, copy.deepcopy(average.module), " *"
        print(f"epoch {epoch} train {running / config.steps_per_epoch:.5f} validation {held_out:.5f}{marker}")
    return best


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--output", type=Path, default=DEFAULT_OUTPUT)
    parser.add_argument("--epochs", type=int, default=40)
    parser.add_argument("--steps-per-epoch", type=int, default=50)
    parser.add_argument("--batch-size", type=int, default=8)
    parser.add_argument("--crop-size", type=int, default=256)
    parser.add_argument("--learning-rate", type=float, default=2e-3)
    parser.add_argument("--seed", type=int, default=0)
    parser.add_argument("--final", action="store_true", help="also score the held-out test runs, once")
    arguments = parser.parse_args()
    config = TrainingConfig(
        epochs=arguments.epochs,
        steps_per_epoch=arguments.steps_per_epoch,
        batch_size=arguments.batch_size,
        crop_size=arguments.crop_size,
        learning_rate=arguments.learning_rate,
        seed=arguments.seed,
    )
    training = cached_examples(DEFAULT_SPLIT.train)
    validation = cached_examples(DEFAULT_SPLIT.validation)
    print(f"{len(training)} training and {len(validation)} validation examples on {pick_device()}")
    network = train(BlendNetwork(), training, validation, config)
    arguments.output.parent.mkdir(parents=True, exist_ok=True)
    exported = serialize(network.to_weights())
    arguments.output.write_bytes(exported)
    network.load_weights(parse(exported))
    print(f"weights written to {arguments.output}")
    device = pick_device()
    print(format_comparison(compare_runs(network, [*training, *validation], device)))
    if arguments.final:
        print("TEST RUNS (read once)")
        print(format_comparison(compare_runs(network, cached_examples(DEFAULT_SPLIT.test), device)))


if __name__ == "__main__":
    main()
