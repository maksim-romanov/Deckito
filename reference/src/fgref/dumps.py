"""Loader for frames dumped by the layer (`dump-FFFFFF-<name>.raw`)."""

import contextlib
from pathlib import Path
from typing import Any

import numpy as np
from numpy.typing import DTypeLike, NDArray

WIDTH, HEIGHT = 1280, 800
DUMP_NAMES = ("copy_hudless", "copy_velocity", "copy_depth", "swapchain", "generated")


def decode_b10g11r11(packed_bytes: NDArray[np.uint8]) -> NDArray[np.float32]:
    """Decodes a B10G11R11 UFLOAT dump (HEIGHT x WIDTH) into float32 RGB in linear units."""
    packed = packed_bytes.view(np.uint32).reshape(HEIGHT, WIDTH)

    def channel(bits: NDArray[np.integer[Any]], mantissa: int, exponent: int) -> NDArray[np.float32]:
        fraction = (bits & ((1 << mantissa) - 1)).astype(np.float32)
        biased_exponent = ((bits >> mantissa) & ((1 << exponent) - 1)).astype(np.int32)
        return np.where(
            biased_exponent == 0,
            fraction / (1 << mantissa) * 2.0**-14,
            (1 + fraction / (1 << mantissa)) * 2.0 ** (biased_exponent - 15),
        )

    return np.stack(
        [channel(packed & 0x7FF, 6, 5), channel((packed >> 11) & 0x7FF, 6, 5), channel((packed >> 22) & 0x3FF, 5, 5)],
        axis=-1,
    ).astype(np.float32)


def dump_path(directory: str, frame_index: int, name: str) -> str:
    matches = list(Path(directory).glob(f"dump-{frame_index:06d}-{name}.raw"))
    if not matches:
        msg = f"no dump {name} for frame {frame_index} in {directory}"
        raise FileNotFoundError(msg)
    return str(matches[0])


def load_frame(directory: str, frame_index: int) -> dict[str, NDArray[np.floating[Any]]]:
    def read_raw(name: str, dtype: DTypeLike) -> NDArray[Any]:
        return np.fromfile(dump_path(directory, frame_index, name), dtype=dtype)

    frame_data = {
        "color": decode_b10g11r11(read_raw("copy_hudless", np.uint8)),
        "velocity": read_raw("copy_velocity", np.uint8).view(np.float16).reshape(HEIGHT, WIDTH, 2).astype(np.float32),
        "depth": read_raw("copy_depth", np.float32).reshape(HEIGHT, WIDTH),
        "presented": read_raw("swapchain", np.uint8).reshape(HEIGHT, WIDTH, 4)[..., [2, 1, 0]].astype(np.float32) / 255,
    }
    with contextlib.suppress(FileNotFoundError):
        frame_data["generated"] = (
            read_raw("generated", np.uint8).reshape(HEIGHT, WIDTH, 4)[..., :3].astype(np.float32) / 255
        )
    return frame_data
