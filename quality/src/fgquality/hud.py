"""HUD benchmark: how well each way of putting the HUD over a generated frame matches the real presented frame.

The generator gets frames P-1 and P+1 and the composed velocity; the truth is the presented frame of P, HUD included.
The pure generated scene comes from fg-bench with the colour without HUD passed as the presented frame, so every
variant here starts from the same scene. Scores are split into the HUD area and the rest of the frame.

  uv run fg-hud --bench target/release/fg-bench [--json out.json]
"""

import argparse
import json
import os
import tempfile
from dataclasses import dataclass, replace
from enum import StrEnum
from pathlib import Path

import numpy as np
from fgref.mvgen import compose_hud
from numpy.typing import NDArray

from fgquality.bench import DEFAULT_BENCH, BenchInput, BenchRunner, bench_input
from fgquality.domain import Triplet
from fgquality.dumps import DEFAULT_DATA, DumpDirectory, load_pairs
from fgquality.metrics import HUD_DIFFERENCE_THRESHOLD, hud_mask, triplet_at

BYTE_MAX = 255.0
OUTPUT_CHANNELS = 4
OPAQUE_ALPHA_BYTE = 255
BGRA_ORDER = (2, 1, 0)
PERFECT_MEAN_SQUARE = 1e-10
MIN_REGION_PIXELS = 50
WIN_MARGIN_DB = 0.05


class HudVariant(StrEnum):
    """Ways of putting the HUD over a generated frame."""

    SCENE_ONLY = "scene_only"
    PRESENTED = "presented"
    THRESHOLD = "threshold"
    TRANSPARENCY = "transparency"
    TRANSPARENCY_CAPPED = "transparency_capped"
    BENCH = "bench"


@dataclass(frozen=True, slots=True, kw_only=True)
class RegionScore:
    """Error of a variant against the truth inside one region."""

    mean_absolute_error: float
    psnr: float


@dataclass(frozen=True, slots=True, kw_only=True)
class VariantScore:
    """Error of a variant in the HUD area and outside it."""

    hud: RegionScore
    outside: RegionScore


def threshold_cutout(
    generated: NDArray[np.float32], presented: NDArray[np.float32], scene: NDArray[np.float32]
) -> NDArray[np.float32]:
    """The earlier behaviour: the presented pixel wherever it differs from the scene by more than the threshold."""
    is_hud = np.abs(presented - scene).max(-1) > HUD_DIFFERENCE_THRESHOLD
    return np.where(is_hud[..., None], presented, generated).astype(np.float32)


class EmptyRegionError(ValueError):
    """Raised when a region has too few pixels to score."""


def region_score(variant: NDArray[np.float32], truth: NDArray[np.float32], region: NDArray[np.bool_]) -> RegionScore:
    """Mean absolute error and PSNR of `variant` against `truth` over `region`; raises EmptyRegionError when tiny."""
    if int(region.sum()) < MIN_REGION_PIXELS:
        message = f"region has fewer than {MIN_REGION_PIXELS} pixels"
        raise EmptyRegionError(message)
    error = (variant - truth)[region]
    mean_square = max(float((error**2).mean()), PERFECT_MEAN_SQUARE)
    return RegionScore(mean_absolute_error=float(np.abs(error).mean()), psnr=float(10.0 * np.log10(1.0 / mean_square)))


def scene_only_presented(triplet: Triplet, path: Path) -> Path:
    """Writes the colour without HUD of the current frame as a BGRA8 presented frame, so fg-bench finds no HUD."""
    scene = np.clip(triplet.current, 0.0, 1.0)
    bytes_bgr = np.round(scene[..., BGRA_ORDER] * BYTE_MAX).astype(np.uint8)
    opaque = np.full((*scene.shape[:2], 1), OPAQUE_ALPHA_BYTE, np.uint8)
    np.concatenate([bytes_bgr, opaque], axis=-1).tofile(path)
    return path


def generated_scene(bench: BenchRunner, files: BenchInput, triplet: Triplet, directory: Path) -> NDArray[np.float32]:
    """The generated frame at t = 0.5 without any HUD handling, as float RGB."""
    scene_files = replace(files, presented=scene_only_presented(triplet, directory / "scene_presented.raw"))
    return bench.run(scene_files, output=directory / "scene.raw", t=0.5).astype(np.float32) / BYTE_MAX


def variant_images(
    bench: BenchRunner, dumps: DumpDirectory, frame_index: int, directory: Path
) -> tuple[Triplet, dict[HudVariant, NDArray[np.float32]]]:
    """The triplet around `frame_index` and every variant's frame for it."""
    triplet = triplet_at(dumps, frame_index)
    velocity_path = directory / "velocity.raw"
    triplet.velocity.astype(np.float16).tofile(velocity_path)
    files = bench_input(dumps, frame_index - 1, frame_index + 1, velocity_path)
    scene = generated_scene(bench, files, triplet, directory)
    presented = triplet.presented.astype(np.float32) / BYTE_MAX
    current = np.clip(triplet.current, 0.0, 1.0)
    bench_frame = bench.run(files, output=directory / "bench.raw", t=0.5).astype(np.float32) / BYTE_MAX
    return triplet, {
        HudVariant.SCENE_ONLY: scene,
        HudVariant.PRESENTED: presented,
        HudVariant.THRESHOLD: threshold_cutout(scene, presented, current),
        HudVariant.TRANSPARENCY: compose_hud(scene, presented, current, deviation_cap=None),
        HudVariant.TRANSPARENCY_CAPPED: compose_hud(scene, presented, current),
        HudVariant.BENCH: bench_frame,
    }


def score_variants(
    triplet: Triplet, images: dict[HudVariant, NDArray[np.float32]]
) -> dict[HudVariant, VariantScore] | None:
    """Scores every variant in the HUD area and outside it; None when the triplet has no HUD to score."""
    truth = triplet.truth_swapchain.astype(np.float32) / BYTE_MAX
    hud = hud_mask(triplet)
    if int(hud.sum()) < MIN_REGION_PIXELS:
        return None
    return {
        variant: VariantScore(hud=region_score(image, truth, hud), outside=region_score(image, truth, ~hud))
        for variant, image in images.items()
    }


def summarise(rows: list[dict[HudVariant, VariantScore]]) -> dict[str, dict[str, float]]:
    """Mean PSNR and error per variant and region, plus wins and losses against the threshold variant."""
    summary: dict[str, dict[str, float]] = {}
    for variant in HudVariant:
        scores = [row[variant] for row in rows]
        gains = [row[variant].hud.psnr - row[HudVariant.THRESHOLD].hud.psnr for row in rows]
        summary[variant.value] = {
            "hud_psnr": float(np.mean([score.hud.psnr for score in scores])),
            "hud_mae": float(np.mean([score.hud.mean_absolute_error for score in scores])),
            "outside_psnr": float(np.mean([score.outside.psnr for score in scores])),
            "outside_mae": float(np.mean([score.outside.mean_absolute_error for score in scores])),
            "wins": float(sum(gain > WIN_MARGIN_DB for gain in gains)),
            "losses": float(sum(gain < -WIN_MARGIN_DB for gain in gains)),
            "worst_gain_db": min(gains),
        }
    return summary


def main() -> None:
    """CLI: scores the HUD variants on every triplet of the packaged pairs and prints one line per variant."""
    parser = argparse.ArgumentParser()
    parser.add_argument("--bench", default=str(DEFAULT_BENCH))
    parser.add_argument("--json")
    arguments = parser.parse_args()
    dumps = DumpDirectory(Path(os.environ.get("FG_DATA") or DEFAULT_DATA))
    bench = BenchRunner(executable=Path(arguments.bench))
    frames = [frame for block in load_pairs().values() for frame in block]
    rows = []
    with tempfile.TemporaryDirectory() as temporary_directory:
        for frame_index in frames:
            triplet, images = variant_images(bench, dumps, frame_index, Path(temporary_directory))
            scores = score_variants(triplet, images)
            if scores is not None:
                rows.append(scores)
    summary = summarise(rows)
    print(f"{len(rows)} triplets; PSNR in dB, mean absolute error x255; wins/losses against the threshold variant")
    for variant, numbers in summary.items():
        print(
            f"  {variant:22s} hud {numbers['hud_psnr']:6.2f} dB mae {255 * numbers['hud_mae']:5.2f}"
            f" | outside {numbers['outside_psnr']:6.2f} dB | wins {numbers['wins']:.0f} losses {numbers['losses']:.0f}"
            f" worst {numbers['worst_gain_db']:+.2f}"
        )
    if arguments.json:
        Path(arguments.json).write_text(json.dumps(summary, indent=1))


if __name__ == "__main__":
    main()
