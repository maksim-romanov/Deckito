"""Train the motion-refinement network.

    uv run python -m student.train --name base --epochs 60
"""

import argparse
import time

import torch
from torch import Tensor

from student.data import ROOT, build_cache, load_split, make_batch
from student.model import FlowStudent, warp

MODELS = ROOT / "data" / "models" / "student"


def gradients(image: Tensor) -> tuple[Tensor, Tensor]:
    return image[..., :, 1:] - image[..., :, :-1], image[..., 1:, :] - image[..., :-1, :]


def loss_function(prediction: Tensor, truth: Tensor) -> Tensor:
    charbonnier = torch.sqrt((prediction - truth) ** 2 + 1e-6).mean()
    edges = sum(torch.abs(a - b).mean() for a, b in zip(gradients(prediction), gradients(truth)))
    return charbonnier + 0.5 * edges


def psnr(prediction: Tensor, truth: Tensor) -> float:
    error = ((prediction.clamp(0, 1) - truth) ** 2).flatten(1).mean(1)
    return float((10 * torch.log10(1.0 / error.clamp_min(1e-10))).mean())


def classical_blend(inputs: tuple[Tensor, ...]) -> Tensor:
    previous, current, forward, backward = inputs
    symmetric = 0.5 * (forward - backward)
    return 0.5 * (warp(previous, -0.5 * symmetric) + warp(current, 0.5 * symmetric))


def main() -> None:
    parser = argparse.ArgumentParser()
    parser.add_argument("--name", default="base")
    parser.add_argument("--channels", type=int, default=8)
    parser.add_argument("--blocks", type=int, default=3)
    parser.add_argument("--downscale", type=int, default=2)
    parser.add_argument("--epochs", type=int, default=60)
    parser.add_argument("--batch", type=int, default=16)
    parser.add_argument("--rate", type=float, default=2e-3)
    parser.add_argument("--crop", type=int, default=256)
    arguments = parser.parse_args()

    torch.manual_seed(0)
    device = torch.device("mps" if torch.backends.mps.is_available() else "cpu")
    build_cache()
    train, validation = load_split("train", device), load_split("validation", device)
    model = FlowStudent(arguments.channels, arguments.blocks, arguments.downscale).to(device)
    print(f"parameters {sum(p.numel() for p in model.parameters())}, "
          f"{model.macs(800, 1280) / 1e9:.2f} GMAC at 1280x800", flush=True)

    steps_per_epoch = train["truth"].shape[0] // arguments.batch
    optimiser = torch.optim.AdamW(model.parameters(), lr=arguments.rate, weight_decay=1e-4)
    schedule = torch.optim.lr_scheduler.CosineAnnealingLR(optimiser, arguments.epochs * steps_per_epoch)
    generator = torch.Generator().manual_seed(0)
    MODELS.mkdir(parents=True, exist_ok=True)
    best = -1.0
    started = time.time()
    for epoch in range(arguments.epochs):
        permutation = torch.randperm(train["truth"].shape[0], generator=generator).to(device)
        model.train()
        total = 0.0
        for step in range(steps_per_epoch):
            indices = permutation[step * arguments.batch:(step + 1) * arguments.batch]
            inputs, truth = make_batch(train, indices, arguments.crop, generator)
            loss = loss_function(model(*inputs), truth)
            optimiser.zero_grad()
            loss.backward()
            optimiser.step()
            schedule.step()
            total += float(loss.detach())
        model.eval()
        scores, baseline = [], []
        with torch.no_grad():
            for first in range(0, validation["truth"].shape[0], 24):
                indices = torch.arange(first, min(first + 24, validation["truth"].shape[0]), device=device)
                inputs, truth = make_batch(validation, indices, None, None)
                scores.append(psnr(model(*inputs), truth))
                baseline.append(psnr(classical_blend(inputs), truth))
        score = sum(scores) / len(scores)
        if score > best:
            best = score
            torch.save({"state": model.state_dict(), "channels": arguments.channels,
                        "blocks": arguments.blocks, "downscale": arguments.downscale},
                       MODELS / f"{arguments.name}.pt")
        print(f"epoch {epoch + 1:3d} loss {total / steps_per_epoch:.4f} validation PSNR {score:.2f} "
              f"(classical blend {sum(baseline) / len(baseline):.2f}) best {best:.2f} "
              f"{time.time() - started:.0f}s", flush=True)


if __name__ == "__main__":
    main()
