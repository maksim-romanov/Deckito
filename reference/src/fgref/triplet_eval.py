"""Quality on three consecutive recorded frames (A, B, C): build B from A and C, compare with real B.

python -m fgref.triplet_eval DUMP_DIR FIRST_FRAME [FIRST_FRAME ...] [--chained]

The flow is the direct velocity of C doubled (the layer feeds one-frame velocity). `--chained` instead
chains C -> B -> A, which smears velocity across edges and scores lower.
The gap is two real frames, harder than live use (one frame), so absolute numbers are a lower bound.
"""

import sys

import numpy as np

from fgref.dumps import load_frame
from fgref.metrics import gradient_error, ssim
from fgref.mvgen import chain_velocity, dilate_by_depth, interpolate


def psnr(a: np.ndarray, b: np.ndarray, mask: np.ndarray) -> float:
    error = np.mean(((np.clip(a, 0, 1) - np.clip(b, 0, 1)) ** 2)[mask])
    return float(10 * np.log10(1 / max(error, 1e-12)))


def evaluate(directory: str, first: int, chained: bool = False) -> dict:
    a, b, c = (load_frame(directory, first + offset) for offset in range(3))
    keep = ~(np.abs(b["presented"] - np.clip(b["color"], 0, 1)).max(axis=-1) > 0.05)
    truth = b["color"]
    velocity = chain_velocity(c["velocity"], b["velocity"]) if chained else c["velocity"] * 2
    flow = dilate_by_depth(velocity, c["depth"], 2)
    variants = {
        "plain average": (a["color"] + c["color"]) / 2,
        "flow": interpolate(a["color"], c["color"], c["presented"], flow),
        "flow + depth rule": interpolate(a["color"], c["color"], c["presented"], flow,
                                         depth_previous=a["depth"], depth_current=c["depth"]),
    }
    return {"motion": float(np.abs(velocity).mean()),
            "scores": {name: {"psnr": psnr(image, truth, keep),
                              "ssim": ssim(np.clip(image, 0, 1), np.clip(truth, 0, 1)),
                              "gradient_error": gradient_error(np.clip(image, 0, 1), np.clip(truth, 0, 1), keep)}
                       for name, image in variants.items()}}


def main() -> None:
    arguments = [argument for argument in sys.argv[1:] if argument != "--chained"]
    chained = "--chained" in sys.argv[1:]
    directory = arguments[0]
    for first in map(int, arguments[1:]):
        result = evaluate(directory, first, chained)
        print(f"frames {first}-{first + 2}: mean motion over the gap {result['motion']:.1f} px "
              f"({'chained' if chained else 'direct'} velocity)")
        for name, scores in result["scores"].items():
            print(f"  {name:<18} {scores['psnr']:6.2f} dB  SSIM {scores['ssim']:.3f}  "
                  f"gradient error {scores['gradient_error']:.4f}")


if __name__ == "__main__":
    main()
