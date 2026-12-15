"""File format of the learned blend weights: what the training tool writes and the layer loads.

Layout, little endian: magic `FGBL`, u32 version, u32 layer count, then per layer u32 outputs, u32 inputs, the kernel as
float16 [output][tap][input] with tap = row * 3 + column, and the bias as float16 [output]. It does not train or run a
network.
"""

import struct
from dataclasses import dataclass

import numpy as np
from numpy.typing import NDArray

MAGIC = b"FGBL"
VERSION = 1
KERNEL_SIDE = 3
HEADER = struct.Struct("<4sII")
LAYER_HEADER = struct.Struct("<II")


@dataclass(frozen=True, slots=True, kw_only=True, eq=False)
class ConvolutionLayer:
    """A 3x3 convolution: `kernel` is outputs x 3 x 3 x inputs, `bias` has one value per output."""

    kernel: NDArray[np.float16]
    bias: NDArray[np.float16]

    def __post_init__(self) -> None:
        outputs, rows, columns, _ = self.kernel.shape
        if (rows, columns) != (KERNEL_SIDE, KERNEL_SIDE) or self.bias.shape != (outputs,):
            message = f"kernel {self.kernel.shape} and bias {self.bias.shape} do not form a 3x3 layer"
            raise ValueError(message)


@dataclass(frozen=True, slots=True, kw_only=True, eq=False)
class BlendWeights:
    layers: tuple[ConvolutionLayer, ...]


def serialize(weights: BlendWeights) -> bytes:
    parts = [HEADER.pack(MAGIC, VERSION, len(weights.layers))]
    for layer in weights.layers:
        outputs, _, _, inputs = layer.kernel.shape
        parts += [
            LAYER_HEADER.pack(outputs, inputs),
            layer.kernel.astype("<f2").tobytes(),
            layer.bias.astype("<f2").tobytes(),
        ]
    return b"".join(parts)


def parse(data: bytes) -> BlendWeights:
    """Reads weights written by `serialize`. Raises ValueError on a wrong magic, version, size or trailing bytes."""
    if len(data) < HEADER.size:
        message = "weights file is shorter than its header"
        raise ValueError(message)
    magic, version, count = HEADER.unpack_from(data)
    if magic != MAGIC or version != VERSION:
        message = f"unsupported weights file: magic {magic!r}, version {version}"
        raise ValueError(message)
    offset = HEADER.size
    layers = []
    for _ in range(count):
        outputs, inputs = LAYER_HEADER.unpack_from(data, offset)
        offset += LAYER_HEADER.size
        kernel_count = outputs * KERNEL_SIDE * KERNEL_SIDE * inputs
        end = offset + (kernel_count + outputs) * 2
        if end > len(data):
            message = "weights file ends inside a layer"
            raise ValueError(message)
        values = np.frombuffer(data, dtype="<f2", count=kernel_count + outputs, offset=offset).astype(np.float16)
        layers.append(
            ConvolutionLayer(
                kernel=values[:kernel_count].reshape(outputs, KERNEL_SIDE, KERNEL_SIDE, inputs),
                bias=values[kernel_count:],
            )
        )
        offset = end
    if offset != len(data):
        message = "weights file has trailing bytes"
        raise ValueError(message)
    return BlendWeights(layers=tuple(layers))
