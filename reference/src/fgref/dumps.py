"""Loader for frames dumped by the layer (`dump-FFFFFF-<name>.raw`)."""

import glob

import numpy as np

WIDTH, HEIGHT = 1280, 800
DUMP_NAMES = ("copy_hudless", "copy_velocity", "copy_depth", "swapchain", "generated")


def decode_b10g11r11(raw: np.ndarray) -> np.ndarray:
    packed = raw.view(np.uint32).reshape(HEIGHT, WIDTH)

    def channel(bits, mantissa, exponent):
        fraction = (bits & ((1 << mantissa) - 1)).astype(np.float32)
        biased = ((bits >> mantissa) & ((1 << exponent) - 1)).astype(np.int32)
        return np.where(biased == 0, fraction / (1 << mantissa) * 2.0 ** -14,
                        (1 + fraction / (1 << mantissa)) * 2.0 ** (biased - 15))

    return np.stack([channel(packed & 0x7FF, 6, 5), channel((packed >> 11) & 0x7FF, 6, 5),
                     channel((packed >> 22) & 0x3FF, 5, 5)], axis=-1).astype(np.float32)


def dump_path(directory: str, frame: int, name: str) -> str:
    matches = glob.glob(f"{directory}/dump-{frame:06d}-{name}.raw")
    if not matches:
        raise FileNotFoundError(f"no dump {name} for frame {frame} in {directory}")
    return matches[0]


def load_frame(directory: str, frame: int) -> dict:
    def raw(name, dtype):
        return np.fromfile(dump_path(directory, frame, name), dtype=dtype)

    frame_data = {
        "color": decode_b10g11r11(raw("copy_hudless", np.uint8)),
        "velocity": raw("copy_velocity", np.uint8).view(np.float16).reshape(HEIGHT, WIDTH, 2).astype(np.float32),
        "depth": raw("copy_depth", np.float32).reshape(HEIGHT, WIDTH),
        "presented": raw("swapchain", np.uint8).reshape(HEIGHT, WIDTH, 4)[..., [2, 1, 0]].astype(np.float32) / 255,
    }
    try:
        frame_data["generated"] = raw("generated", np.uint8).reshape(HEIGHT, WIDTH, 4)[..., :3].astype(np.float32) / 255
    except FileNotFoundError:
        pass
    return frame_data
