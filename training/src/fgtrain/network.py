"""The blend network: three 3x3 convolutions at 1/8 resolution that weigh three candidate frames per pixel.

It mirrors what the layer will run: the logits are upsampled bilinearly, a softmax over the candidates gives the
weights, and the blended frame is their weighted sum. It does not load data or train.
"""

import numpy as np
import torch
from fgquality.blend_data import CANDIDATE_COUNT, FEATURE_CHANNELS, FEATURE_STRIDE
from fgquality.blend_weights import BlendWeights, ConvolutionLayer
from torch import nn
from torch.nn import functional

HIDDEN_CHANNELS = 16
GENERATED_INDEX = 2
GENERATED_START_LOGIT = 4.0


class BlendNetwork(nn.Module):
    def __init__(self) -> None:
        super().__init__()
        self.convolutions = nn.ModuleList(
            [
                nn.Conv2d(FEATURE_CHANNELS, HIDDEN_CHANNELS, kernel_size=3, padding=1),
                nn.Conv2d(HIDDEN_CHANNELS, HIDDEN_CHANNELS, kernel_size=3, padding=1),
                nn.Conv2d(HIDDEN_CHANNELS, CANDIDATE_COUNT, kernel_size=3, padding=1),
            ]
        )
        self.start_as_generated()

    def start_as_generated(self) -> None:
        """Begins with the generator's own frame, so training can only move away from it where that helps."""
        head = self.convolutions[-1]
        nn.init.zeros_(head.weight)
        nn.init.zeros_(head.bias)
        with torch.no_grad():
            head.bias[GENERATED_INDEX] = GENERATED_START_LOGIT

    def forward(self, features: torch.Tensor) -> torch.Tensor:
        """Logits of shape batch x candidates x height/8 x width/8 for features of batch x channels x h x w."""
        hidden = features
        for convolution in self.convolutions[:-1]:
            hidden = functional.relu(convolution(hidden))
        return self.convolutions[-1](hidden)

    def generate(self, features: torch.Tensor, candidates: torch.Tensor) -> torch.Tensor:
        """The blended frame (batch x 3 x height x width) of candidates batch x candidates x 3 x height x width."""
        full = functional.interpolate(self(features), scale_factor=FEATURE_STRIDE, mode="bilinear", align_corners=False)
        weights = torch.softmax(full, dim=1)
        return (weights.unsqueeze(2) * candidates).sum(dim=1)

    def to_weights(self) -> BlendWeights:
        layers = []
        for convolution in self.convolutions:
            kernel = convolution.weight.detach().cpu().permute(0, 2, 3, 1).numpy()
            layers.append(
                ConvolutionLayer(
                    kernel=kernel.astype(np.float16),
                    bias=convolution.bias.detach().cpu().numpy().astype(np.float16),
                )
            )
        return BlendWeights(layers=tuple(layers))

    def load_weights(self, weights: BlendWeights) -> None:
        with torch.no_grad():
            for convolution, layer in zip(self.convolutions, weights.layers, strict=True):
                convolution.weight.copy_(torch.from_numpy(layer.kernel.astype(np.float32)).permute(0, 3, 1, 2))
                convolution.bias.copy_(torch.from_numpy(layer.bias.astype(np.float32)))
