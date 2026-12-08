"""Quality on three consecutive recorded frames (A, B, C): build B from A and C, compare with real B.

python -m fgref.triplet_eval DUMP_DIR FIRST_FRAME [FIRST_FRAME ...]

The gap here is two real frames, harder than real use (one frame), so numbers are a lower bound.
"""

import glob
import sys

import numpy as np

from fgref.gpu_match import HEIGHT, WIDTH, decode_b10g11r11
from fgref.mvgen import chain_velocity, dilate_by_depth, interpolate


def load(directory: str, frame: int) -> dict:
    def raw(name, dtype):
        return np.fromfile(glob.glob(f"{directory}/dump-{frame:06d}-{name}.raw")[0], dtype=dtype)

    return {
        "color": decode_b10g11r11(raw("copy_hudless", np.uint8)),
        "velocity": raw("copy_velocity", np.uint8).view(np.float16).reshape(HEIGHT, WIDTH, 2).astype(np.float32),
        "depth": raw("copy_depth", np.float32).reshape(HEIGHT, WIDTH),
        "presented": raw("swapchain", np.uint8).reshape(HEIGHT, WIDTH, 4)[..., [2, 1, 0]].astype(np.float32) / 255,
        "generated": raw("generated", np.uint8).reshape(HEIGHT, WIDTH, 4)[..., :3].astype(np.float32) / 255,
    }


def psnr(a: np.ndarray, b: np.ndarray, mask: np.ndarray) -> float:
    error = np.mean(((np.clip(a, 0, 1) - np.clip(b, 0, 1)) ** 2)[mask])
    return float(10 * np.log10(1 / max(error, 1e-12)))


def main() -> None:
    directory = sys.argv[1]
    for first in map(int, sys.argv[2:]):
        a, b, c = (load(directory, first + offset) for offset in range(3))
        hud = np.abs(b["presented"] - np.clip(b["color"], 0, 1)).max(axis=-1) > 0.05
        keep = ~hud
        truth = b["color"]
        blend = (a["color"] + c["color"]) / 2
        velocity_pair = chain_velocity(c["velocity"], b["velocity"])
        flow = dilate_by_depth(velocity_pair, c["depth"], 2)
        flat = interpolate(a["color"], c["color"], c["presented"], flow)
        deep = interpolate(a["color"], c["color"], c["presented"], flow,
                           depth_previous=a["depth"], depth_current=c["depth"])
        motion = np.abs(velocity_pair).mean()
        print(f"frames {first}-{first + 2}: mean motion over the gap {motion:.1f} px")
        print(f"  plain average {psnr(blend, truth, keep):.2f} dB")
        print(f"  flow, no depth {psnr(flat, truth, keep):.2f} dB")
        print(f"  flow + depth   {psnr(deep, truth, keep):.2f} dB")

        # In-game GPU output for the pair (first, first+1) against the mirror, as a pipeline check.
        mirror = interpolate(a["color"], b["color"], b["presented"],
                             dilate_by_depth(b["velocity"], b["depth"], 2),
                             depth_previous=a["depth"], depth_current=b["depth"])
        difference = np.abs(b["generated"] - mirror).max(axis=-1)
        print(f"  in-game GPU output vs mirror: {psnr(b['generated'], mirror, np.ones_like(keep)):.2f} dB, "
              f"{100 * (difference > 2 / 255).mean():.2f}% pixels differ by more than 2/255")


if __name__ == "__main__":
    main()
