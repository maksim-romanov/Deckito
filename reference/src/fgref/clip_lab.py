"""Compare methods on real clips.

uv run python -m fgref.clip_lab ../data/raw --gap 2
"""

import argparse
from pathlib import Path

import numpy as np

from fgref.clips import TripletOptions, triplets
from fgref.metrics import psnr, ssim
from fgref.pipeline import generate_frame


def main() -> None:
    """CLI: compares the reference generator's methods on triplets sampled from the video clips in a directory.

    Prints PSNR and SSIM per method.
    """
    parser = argparse.ArgumentParser()
    parser.add_argument("directory", type=Path)
    parser.add_argument("--gap", type=int, default=2)
    parser.add_argument("--width", type=int, default=480)
    parser.add_argument("--samples", type=int, default=8)
    parser.add_argument("--dense", action="store_true")
    arguments = parser.parse_args()

    print(f"gap {arguments.gap} frames, width {arguments.width}\n")
    print("| clip | triplets | average PSNR | ours PSNR | average SSIM | ours SSIM | ours better |")
    print("|---|---|---|---|---|---|---|")
    for path in sorted(arguments.directory.glob("*.mp4")):
        rows = []
        options = TripletOptions(width=arguments.width, gap=arguments.gap, samples=arguments.samples)
        for previous, middle, current in triplets(path, options=options):
            average = 0.5 * (previous + current)
            ours = generate_frame(previous, current, dense=arguments.dense)
            rows.append((psnr(average, middle), psnr(ours, middle), ssim(average, middle), ssim(ours, middle)))
        table = np.array(rows)
        mean = table.mean(axis=0)
        better = (table[:, 1] > table[:, 0]).mean() * 100
        print(
            f"| {path.stem} | {len(rows)} | {mean[0]:.2f} | {mean[1]:.2f} | "
            f"{mean[2]:.3f} | {mean[3]:.3f} | {better:.0f}% |"
        )


if __name__ == "__main__":
    main()
