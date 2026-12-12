"""Quality on three consecutive recorded frames (A, B, C): build B from A and C, compare with real B.

python -m fgref.triplet_eval DUMP_DIR FIRST_FRAME [FIRST_FRAME ...] [--chained]

The flow is the direct velocity of C doubled (the layer feeds one-frame velocity). `--chained` instead
chains C -> B -> A, which smears velocity across edges and scores lower.
The gap is two real frames, harder than live use (one frame), so absolute numbers are a lower bound.
"""

import sys
from typing import TypedDict

import numpy as np

from fgref.dumps import load_frame
from fgref.metrics import gradient_error, ssim
from fgref.mvgen import HUD_DIFFERENCE_THRESHOLD, chain_velocity, dilate_by_depth, interpolate


def psnr(estimate: np.ndarray, truth: np.ndarray, mask: np.ndarray) -> float:
    error = np.mean(((np.clip(estimate, 0, 1) - np.clip(truth, 0, 1)) ** 2)[mask])
    return float(10 * np.log10(1 / max(error, 1e-12)))


class Scores(TypedDict):
    psnr: float
    ssim: float
    gradient_error: float


class Evaluation(TypedDict):
    motion: float
    scores: dict[str, Scores]


def evaluate(directory: str, first_frame_index: int, *, chained: bool = False) -> Evaluation:
    """Scores the interpolation variants on the recorded triplet at `first_frame_index`.

    Compares against the middle real frame, outside the HUD; `chained` composes velocity across both gaps.
    """
    previous, middle, current = (load_frame(directory, first_frame_index + offset) for offset in range(3))
    non_hud = ~(np.abs(middle["presented"] - np.clip(middle["color"], 0, 1)).max(axis=-1) > HUD_DIFFERENCE_THRESHOLD)
    truth = middle["color"]
    velocity = chain_velocity(current["velocity"], middle["velocity"]) if chained else current["velocity"] * 2
    flow = dilate_by_depth(velocity, current["depth"], 2)
    variants = {
        "plain average": (previous["color"] + current["color"]) / 2,
        "flow": interpolate(previous["color"], current["color"], current["presented"], flow),
        "flow + depth rule": interpolate(
            previous["color"],
            current["color"],
            current["presented"],
            flow,
            depth_previous=previous["depth"],
            depth_current=current["depth"],
        ),
    }
    return {
        "motion": float(np.abs(velocity).mean()),
        "scores": {
            name: {
                "psnr": psnr(image, truth, non_hud),
                "ssim": ssim(np.clip(image, 0, 1), np.clip(truth, 0, 1)),
                "gradient_error": gradient_error(np.clip(image, 0, 1), np.clip(truth, 0, 1), non_hud),
            }
            for name, image in variants.items()
        },
    }


def main() -> None:
    arguments = [argument for argument in sys.argv[1:] if argument != "--chained"]
    chained = "--chained" in sys.argv[1:]
    directory = arguments[0]
    for first_frame_index in map(int, arguments[1:]):
        result = evaluate(directory, first_frame_index, chained=chained)
        print(
            f"frames {first_frame_index}-{first_frame_index + 2}: mean motion over the gap {result['motion']:.1f} px "
            f"({'chained' if chained else 'direct'} velocity)"
        )
        for name, scores in result["scores"].items():
            print(
                f"  {name:<18} {scores['psnr']:6.2f} dB  SSIM {scores['ssim']:.3f}  "
                f"gradient error {scores['gradient_error']:.4f}"
            )


if __name__ == "__main__":
    main()
