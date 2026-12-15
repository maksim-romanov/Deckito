"""Batches of random crops from cached blend examples, as tensors.

Crops are aligned to the 1/8 feature grid and mirrored at random; the flow channels change sign with the mirror. It
does not decide which runs to train on.
"""

import random
from collections.abc import Sequence
from dataclasses import dataclass

import numpy as np
import torch
from fgquality.blend_data import FEATURE_STRIDE, BlendExample, flip_example

BYTE_MAX = 255.0


@dataclass(frozen=True, slots=True, kw_only=True, eq=False)
class Batch:
    """Tensors of one batch.

    features: batch x channels x h x w; candidates: batch x 3 x 3 x H x W; truth: batch x 3 x H x W in 0..1;
    subjects: batch x 1 x H x W, 1 on the hero ring and thin vertical edges.
    """

    features: torch.Tensor
    candidates: torch.Tensor
    truth: torch.Tensor
    subjects: torch.Tensor

    def to(self, device: torch.device) -> "Batch":
        return Batch(
            features=self.features.to(device),
            candidates=self.candidates.to(device),
            truth=self.truth.to(device),
            subjects=self.subjects.to(device),
        )


def to_batch(examples: Sequence[BlendExample]) -> Batch:
    """Stacks examples of equal size into one batch."""
    return Batch(
        features=torch.from_numpy(np.stack([example.features for example in examples]).astype(np.float32)).permute(
            0, 3, 1, 2
        ),
        candidates=torch.from_numpy(
            np.stack([example.candidates for example in examples]).astype(np.float32) / BYTE_MAX
        ).permute(0, 1, 4, 2, 3),
        truth=torch.from_numpy(np.stack([example.truth for example in examples]).astype(np.float32) / BYTE_MAX).permute(
            0, 3, 1, 2
        ),
        subjects=torch.from_numpy(np.stack([example.subjects for example in examples]).astype(np.float32)).unsqueeze(1),
    )


def crop(example: BlendExample, *, top: int, left: int, size: int) -> BlendExample:
    """The square crop of `size` pixels at (`top`, `left`); both are multiples of the feature stride."""
    cell = size // FEATURE_STRIDE
    top_cell, left_cell = top // FEATURE_STRIDE, left // FEATURE_STRIDE
    return BlendExample(
        run=example.run,
        candidates=example.candidates[:, top : top + size, left : left + size],
        features=example.features[top_cell : top_cell + cell, left_cell : left_cell + cell],
        truth=example.truth[top : top + size, left : left + size],
        subjects=example.subjects[top : top + size, left : left + size],
        span=example.span,
    )


@dataclass(frozen=True, slots=True, kw_only=True)
class CropSampler:
    examples: Sequence[BlendExample]
    size: int
    generator: random.Random

    def batch(self, count: int) -> Batch:
        return to_batch([self.one() for _ in range(count)])

    def one(self) -> BlendExample:
        example = self.generator.choice(self.examples)
        height, width = example.truth.shape[:2]
        top = self.generator.randrange(0, height - self.size + 1, FEATURE_STRIDE)
        left = self.generator.randrange(0, width - self.size + 1, FEATURE_STRIDE)
        return flip_example(
            crop(example, top=top, left=left, size=self.size),
            horizontal=self.generator.random() < 0.5,  # noqa: PLR2004
            vertical=self.generator.random() < 0.5,  # noqa: PLR2004
        )
