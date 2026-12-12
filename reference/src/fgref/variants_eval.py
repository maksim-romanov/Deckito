"""Compares interpolation variants on recorded triplets (direct flow).

python -m fgref.variants_eval DIR FIRST [FIRST ...]
"""

import sys
from typing import TypedDict

import numpy as np

from fgref.dumps import load_frame
from fgref.metrics import gradient_error, ssim
from fgref.mvgen import HUD_DIFFERENCE_THRESHOLD, InterpolateOptions, dilate_by_depth, interpolate
from fgref.triplet_eval import psnr


class MirrorOptions(TypedDict, total=False):
    """Keyword options of the legacy interpolate mirror."""

    t: float
    consistency_low: float
    consistency_high: float
    hud_threshold: float
    occlusion_low: float
    occlusion_high: float
    fallback_to: str
    cubic: bool


VARIANTS: dict[str, MirrorOptions] = {
    "deployed (current fallback)": {},
    "blend fallback": {"fallback_to": "blend"},
    "no fallback": {"consistency_low": 10.0, "consistency_high": 11.0},
    "cubic": {"cubic": True},
    "cubic + blend": {"cubic": True, "fallback_to": "blend"},
    "blend, wide 0.06-0.20": {"fallback_to": "blend", "consistency_low": 0.06, "consistency_high": 0.20},
    "blend, wide 0.10-0.30": {"fallback_to": "blend", "consistency_low": 0.10, "consistency_high": 0.30},
}


def laplacian_variance(image: np.ndarray) -> float:
    grey = np.clip(image, 0, 1).mean(axis=-1)
    laplacian = -4 * grey[1:-1, 1:-1] + grey[:-2, 1:-1] + grey[2:, 1:-1] + grey[1:-1, :-2] + grey[1:-1, 2:]
    return float(laplacian.var())


def main() -> None:
    """CLI: scores interpolate option variants on recorded triplets.

    Argv: dump directory, first frame indices. Prints mean PSNR, SSIM and sharpness per variant.
    """
    directory = sys.argv[1]
    totals: dict[str, list[tuple[float, float, float, float]]] = {name: [] for name in VARIANTS}
    for first_frame_index in map(int, sys.argv[2:]):
        previous, middle, current = (load_frame(directory, first_frame_index + offset) for offset in range(3))
        non_hud = ~(
            np.abs(middle["presented"] - np.clip(middle["color"], 0, 1)).max(axis=-1) > HUD_DIFFERENCE_THRESHOLD
        )
        truth = np.clip(middle["color"], 0, 1)
        flow = dilate_by_depth(current["velocity"] * 2, current["depth"], 2)
        print(
            f"frames {first_frame_index}-{first_frame_index + 2}: "
            f"mean motion {np.abs(current['velocity'] * 2).mean():.1f} px, "
            f"truth sharpness {laplacian_variance(truth):.5f}"
        )
        for name, options in VARIANTS.items():
            image = np.clip(
                interpolate(
                    previous["color"],
                    current["color"],
                    current["presented"],
                    flow,
                    depth_previous=previous["depth"],
                    depth_current=current["depth"],
                    options=InterpolateOptions(**options),
                ),
                0,
                1,
            )
            row = (
                psnr(image, truth, non_hud),
                ssim(image, truth),
                gradient_error(image, truth, non_hud),
                laplacian_variance(image),
            )
            totals[name].append(row)
            print(f"  {name:<28} {row[0]:6.2f} dB  SSIM {row[1]:.3f}  grad {row[2]:.4f}  sharp {row[3]:.5f}")
    print("mean over triplets")
    for name, rows in totals.items():
        mean = np.mean(rows, axis=0)
        print(f"  {name:<28} {mean[0]:6.2f} dB  SSIM {mean[1]:.3f}  grad {mean[2]:.4f}  sharp {mean[3]:.5f}")


if __name__ == "__main__":
    main()
