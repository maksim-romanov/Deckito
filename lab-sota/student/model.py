"""Tiny motion-refinement network with differentiable warping.

Starts from the classical symmetric flow. At reduced resolution it predicts a flow correction for
each source frame and an occlusion mask; both source frames are then warped at full resolution
and blended, so the loss on the true middle frame trains the motion directly. With zero weights
the output equals the plain blend of the two classically warped frames.
"""

import torch
from torch import Tensor, nn
from torch.nn import functional

INPUT_CHANNELS = 15
OUTPUT_CHANNELS = 5
FLOW_RANGE = 6.0


def warp(image: Tensor, flow: Tensor) -> Tensor:
    """Backward warp: the output at x samples `image` at x + flow(x)."""
    _, _, height, width = image.shape
    ys, xs = torch.meshgrid(torch.arange(height, device=image.device, dtype=image.dtype),
                            torch.arange(width, device=image.device, dtype=image.dtype), indexing="ij")
    grid_x = (xs + flow[:, 0]) / (width - 1) * 2 - 1
    grid_y = (ys + flow[:, 1]) / (height - 1) * 2 - 1
    return functional.grid_sample(image, torch.stack([grid_x, grid_y], dim=-1), mode="bilinear",
                                  padding_mode="border", align_corners=True)


class FlowStudent(nn.Module):
    def __init__(self, channels: int = 8, blocks: int = 3, downscale: int = 2) -> None:
        super().__init__()
        self.downscale = downscale
        layers: list[nn.Module] = [nn.Conv2d(INPUT_CHANNELS, channels, 3, padding=1), nn.ReLU()]
        for _ in range(blocks):
            layers += [nn.Conv2d(channels, channels, 3, padding=1), nn.ReLU()]
        self.body = nn.Sequential(*layers)
        self.head = nn.Conv2d(channels, OUTPUT_CHANNELS, 3, padding=1)
        nn.init.zeros_(self.head.weight)
        nn.init.zeros_(self.head.bias)

    def forward(self, previous: Tensor, current: Tensor, forward_flow: Tensor,
                backward_flow: Tensor) -> Tensor:
        symmetric = 0.5 * (forward_flow - backward_flow)
        sample_previous = -0.5 * symmetric
        sample_current = 0.5 * symmetric
        warped_previous = warp(previous, sample_previous)
        warped_current = warp(current, sample_current)
        disagreement = (warped_previous - warped_current).abs().mean(dim=1, keepdim=True)
        features = torch.cat([previous, current, warped_previous, warped_current, symmetric / 8.0,
                              disagreement], dim=1)
        raw = self.head(self.body(functional.avg_pool2d(features, self.downscale)))
        raw = functional.interpolate(raw, scale_factor=self.downscale, mode="bilinear", align_corners=False)
        correction_previous = FLOW_RANGE * torch.tanh(raw[:, 0:2])
        correction_current = FLOW_RANGE * torch.tanh(raw[:, 2:4])
        mask = torch.sigmoid(raw[:, 4:5])
        return (mask * warp(previous, sample_previous + correction_previous)
                + (1 - mask) * warp(current, sample_current + correction_current))

    def macs(self, height: int, width: int) -> int:
        pixels = (height // self.downscale) * (width // self.downscale)
        total = 0
        for layer in self.modules():
            if isinstance(layer, nn.Conv2d):
                kernel = layer.kernel_size[0] * layer.kernel_size[1]
                total += kernel * layer.in_channels * layer.out_channels * pixels
        return total
