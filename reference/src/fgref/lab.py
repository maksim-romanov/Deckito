"""Run every method on the synthetic scenes and print a comparison table.

uv run python -m fgref.lab
"""

from pathlib import Path

import cv2
import numpy as np

from fgref.flow import estimate_flow
from fgref.hud import preserve_static, static_mask
from fgref.metrics import endpoint_error, psnr, ssim
from fgref.synthetic import SceneSpec, make_triplet
from fgref.warp import interpolate

SCENES = {
    "pan": SceneSpec(object_velocity=None),
    "pan + object": SceneSpec(),
    "large motion": SceneSpec(background_velocity=(9.0, -5.0), object_velocity=(-14.0, 9.0)),
    "pan + object + hud": SceneSpec(hud=True),
}
CROP = 16


def methods(previous: np.ndarray, current: np.ndarray) -> tuple[dict[str, np.ndarray], np.ndarray]:
    flow = estimate_flow(previous, current)
    warped, _ = interpolate(previous, current, flow)
    bidirectional, _ = interpolate(previous, current, [flow, -estimate_flow(current, previous)])
    kept = preserve_static(warped, current, static_mask(previous, current))
    return {
        "repeat current": current,
        "average": 0.5 * (previous + current),
        "flow + warp": warped,
        "flow + warp + static": kept,
        "two flows + static": preserve_static(bidirectional, current, static_mask(previous, current)),
    }, flow


def main() -> None:
    """CLI: scores the reference methods on the synthetic scenes.

    Prints a Markdown table and writes comparison strips to out/.
    """
    output_directory = Path("out")
    output_directory.mkdir(exist_ok=True)
    print("| scene | method | PSNR | SSIM | PSNR occlusion | PSNR hud |")
    print("|---|---|---|---|---|---|")
    for name, spec in SCENES.items():
        triplet = make_triplet(spec)
        results, flow = methods(triplet.previous, triplet.current)
        for method, image in results.items():
            occlusion = psnr(image, triplet.middle, triplet.occlusion_zone, CROP)
            hud_psnr = psnr(image, triplet.middle, triplet.hud_mask, CROP) if triplet.hud_mask.any() else float("nan")
            print(
                f"| {name} | {method} | {psnr(image, triplet.middle, crop=CROP):.2f} | "
                f"{ssim(image, triplet.middle, CROP):.3f} | {occlusion:.2f} | {hud_psnr:.2f} |"
            )
        print(f"| {name} | flow end-point error (px) | {endpoint_error(flow, triplet.flow, crop=CROP):.2f} | | | |")
        strip = np.concatenate([triplet.middle, results["average"], results["two flows + static"]], axis=1)
        cv2.imwrite(
            str(output_directory / f"{name.replace(' ', '_').replace('+', 'and')}.png"),
            cv2.cvtColor((strip * 255).astype(np.uint8), cv2.COLOR_RGB2BGR),
        )


if __name__ == "__main__":
    main()
