"""Training loss: L1 plus the hard-pixel and thin-structure terms the frame-interpolation papers use.

Terms (weights are fields of `LossWeights`): L1 over the frame; L1 over the worst 10% of pixels per image (ExtraNet,
https://sites.cs.ucsb.edu/~lingqi/publications/paper_extranet.pdf); L1 over pixels the generator marked as holes,
normalised by their count (ExtraSS disocclusion term); L1 on a Laplacian pyramid (RIFE, https://arxiv.org/pdf/2011.06294).
"""

from dataclasses import dataclass

import torch
from torch.nn import functional

WORST_FRACTION = 0.1
PYRAMID_LEVELS = 3
HOLE_CHANNELS = slice(13, 16)


@dataclass(frozen=True, slots=True, kw_only=True)
class LossWeights:
    frame: float = 1.0
    worst: float = 1.0
    holes: float = 1.0
    pyramid: float = 1.0
    subjects: float = 2.0


def worst_pixels_loss(error: torch.Tensor) -> torch.Tensor:
    """Mean of the largest `WORST_FRACTION` of per-pixel errors of each image."""
    flat = error.flatten(start_dim=1)
    count = max(1, int(flat.shape[1] * WORST_FRACTION))
    return flat.topk(count, dim=1).values.mean()


def hole_loss(error: torch.Tensor, features: torch.Tensor, scale: int) -> torch.Tensor:
    """Mean error over pixels whose 1/8-resolution cell contains a hole of any kind."""
    holes = features[:, HOLE_CHANNELS].sum(dim=1, keepdim=True)
    mask = functional.interpolate((holes > 0).float(), scale_factor=scale, mode="nearest")
    return (error.mean(dim=1, keepdim=True) * mask).sum() / mask.sum().clamp(min=1.0)


def subject_loss(error: torch.Tensor, subjects: torch.Tensor) -> torch.Tensor:
    """Mean error over the hero outline ring and thin vertical edges of the real frame."""
    return (error.mean(dim=1, keepdim=True) * subjects).sum() / subjects.sum().clamp(min=1.0)


def laplacian_pyramid(image: torch.Tensor) -> list[torch.Tensor]:
    levels = []
    current = image
    for _ in range(PYRAMID_LEVELS):
        smaller = functional.avg_pool2d(current, kernel_size=2)
        levels.append(current - functional.interpolate(smaller, scale_factor=2, mode="bilinear", align_corners=False))
        current = smaller
    levels.append(current)
    return levels


def pyramid_loss(generated: torch.Tensor, truth: torch.Tensor) -> torch.Tensor:
    pairs = zip(laplacian_pyramid(generated), laplacian_pyramid(truth), strict=True)
    return torch.stack([functional.l1_loss(first, second) for first, second in pairs]).sum()


def blend_loss(
    generated: torch.Tensor,
    truth: torch.Tensor,
    features: torch.Tensor,
    subjects: torch.Tensor,
    weights: LossWeights = LossWeights(),
) -> torch.Tensor:
    """The weighted sum of the terms for images of batch x 3 x height x width in 0..1."""
    error = (generated - truth).abs()
    scale = generated.shape[-1] // features.shape[-1]
    return (
        weights.frame * error.mean()
        + weights.worst * worst_pixels_loss(error)
        + weights.holes * hole_loss(error, features, scale)
        + weights.pyramid * pyramid_loss(generated, truth)
        + weights.subjects * subject_loss(error, subjects)
    )
