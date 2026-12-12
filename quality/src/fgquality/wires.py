#!/usr/bin/env python3
"""Thin-line ("wire") artifacts in generated frames.

One-pixel contour copies that float next to a moving silhouette.

A wire pixel is darker (or brighter) than both neighbours on at least one axis at distance two,
which a step edge never is. Two numbers per generated frame, both as a share of the frame:

Only pixels that are sky (depth 0) in both source frames count; texture elsewhere would swamp
the signal.

  excess    thin pixels in the generated frame minus the mean of the two real frames around it.
            Needs no ground truth, works on any recording of consecutive frames.
  spurious  thin pixels in the generated frame with no thin pixel within `--near` pixels in the
            real frame at the same time (t = 1/3, 2/3 between Q and Q+3). Pessimistic: the gap is
            three real frames. Needs three frames of ground truth.

Both are split by what the generator did at that pixel (resolved surface, crack, disocclusion,
nothing found), read from the generator's own debug layer.

  uv run fg-wires --data data/diag/trail-02 --bench target/release/fg-bench [--json out.json]
"""

import argparse
import json
import tempfile
from dataclasses import dataclass
from pathlib import Path
from typing import Any

import numpy as np
from numpy.typing import NDArray

from fgquality import quad
from fgquality.bench import DEFAULT_BENCH, BenchRunner, bench_input
from fgquality.dumps import DumpDirectory
from fgquality.imaging import luma_rec709

THIN_THRESHOLD = 0.06
HUD_THRESHOLD = 0.06
HUD_RADIUS = 4
SKY_DEPTH = 1e-7
MIN_SKY_SHARE = 0.02
IMAGE_LAYER = 0  # fg-bench layer that holds the generated frame
KIND_LAYER = 2  # fg-bench debug layer that paints the hole kinds
KIND_COLOUR_TOLERANCE = 6  # max per-channel distance in 8-bit units
KIND_COLOURS = {
    "surface": (13, 13, 13),
    "crack": (255, 217, 51),
    "disocclusion": (255, 89, 26),
    "nothing": (255, 26, 204),
}
KINDS = tuple(KIND_COLOURS)


def shifted(image: NDArray[Any], dy: int, dx: int) -> NDArray[Any]:
    """image[y + dy, x + dx] with the border replicated."""
    height, width = image.shape
    padded = np.pad(image, ((2, 2), (2, 2)), mode="edge")
    return padded[2 + dy : 2 + dy + height, 2 + dx : 2 + dx + width]


def thinness(luma_image: NDArray[Any], distance: int = 2) -> NDArray[Any]:
    """How much a pixel stands out from both neighbours on its best axis (0 on step edges)."""
    best = np.zeros_like(luma_image)
    for dy, dx in ((0, 1), (1, 0), (1, 1), (1, -1)):
        first = shifted(luma_image, dy * distance, dx * distance)
        second = shifted(luma_image, -dy * distance, -dx * distance)
        dark = np.minimum(first - luma_image, second - luma_image)
        bright = np.minimum(luma_image - first, luma_image - second)
        best = np.maximum(best, np.maximum(dark, bright))
    return best


def thin_mask(rgb: NDArray[Any], threshold: float = THIN_THRESHOLD) -> NDArray[np.bool_]:
    return thinness(luma_rec709(rgb)) > threshold


def dilate(mask: NDArray[np.bool_], radius: int) -> NDArray[np.bool_]:
    height, width = mask.shape
    padded = np.pad(mask, radius)
    out = np.zeros_like(mask)
    for dy in range(-radius, radius + 1):
        for dx in range(-radius, radius + 1):
            out |= padded[radius + dy : radius + dy + height, radius + dx : radius + dx + width]
    return out


def hud_mask(swapchain_u8: NDArray[np.uint8], hudless: NDArray[Any]) -> NDArray[np.bool_]:
    difference = np.abs(swapchain_u8.astype(np.float32) / 255.0 - np.clip(hudless, 0, 1)).max(-1)
    return dilate(difference > HUD_THRESHOLD, HUD_RADIUS)


def classify_kinds(kind_image: NDArray[np.uint8]) -> NDArray[np.int8]:
    """Per-pixel kind index (into KINDS) from the generator's hole-kind debug layer."""
    kinds = np.zeros(kind_image.shape[:2], dtype=np.int8)
    for index, name in enumerate(KINDS):
        colour = np.array(KIND_COLOURS[name], dtype=np.int32)
        kinds[np.abs(kind_image.astype(np.int32) - colour).max(-1) <= KIND_COLOUR_TOLERANCE] = index
    return kinds


def excess_share(
    generated: NDArray[Any], previous: NDArray[Any], current: NDArray[Any], ignore: NDArray[np.bool_]
) -> float:
    """Thin pixels added by the generator, as a share of the non-ignored frame."""
    keep = ~ignore
    generated_count = int((thin_mask(generated) & keep).sum())
    real_count = 0.5 * (int((thin_mask(previous) & keep).sum()) + int((thin_mask(current) & keep).sum()))
    return (generated_count - real_count) / max(int(keep.sum()), 1)


def spurious_share(
    generated: NDArray[Any], truth: NDArray[Any], ignore: NDArray[np.bool_], near: int = 2
) -> tuple[NDArray[np.bool_], float]:
    """Thin pixels with no thin pixel of the real frame nearby, as a share of the frame."""
    keep = ~ignore
    spurious = thin_mask(generated) & ~dilate(thin_mask(truth), near) & keep
    return spurious, int(spurious.sum()) / max(int(keep.sum()), 1)


def by_kind(mask: NDArray[np.bool_], kinds: NDArray[np.int8], keep: NDArray[np.bool_]) -> dict[str, float]:
    total = max(int(keep.sum()), 1)
    return {name: float((mask & (kinds == index) & keep).sum()) / total for index, name in enumerate(KINDS)}


@dataclass(frozen=True, slots=True, kw_only=True)
class MeasureRequest:
    previous: int
    current: int
    t: float
    velocity: NDArray[Any]
    truth_frame: int | None


def measure(
    dumps: DumpDirectory, bench: BenchRunner, request: MeasureRequest, temporary_directory: Path
) -> dict[str, Any] | None:
    """Generates the frame at t between two recorded frames and measures its wires.

    Wires are measured on the pixels that are sky in both of them (smooth background, where a one-pixel line cannot
    be texture). Returns None when the frames have too little sky.
    """
    previous, current, t = request.previous, request.current, request.t
    velocity_path = temporary_directory / "velocity.raw"
    request.velocity.astype(np.float16).tofile(velocity_path)
    files = bench_input(dumps, previous, current, velocity_path)
    output = temporary_directory / "out.raw"
    generated = bench.run(files, output=output, t=t, layer=IMAGE_LAYER)
    kinds = classify_kinds(bench.run(files, output=output, t=t, layer=KIND_LAYER))
    first, last = dumps.frame(previous), dumps.frame(current)
    sky = (first.depth <= SKY_DEPTH) & (last.depth <= SKY_DEPTH)
    ignore = hud_mask(last.swapchain, last.hudless) | ~sky
    keep = ~ignore
    if int(keep.sum()) < MIN_SKY_SHARE * keep.size:
        return None
    previous_u8 = (np.clip(first.hudless, 0, 1) * 255 + 0.5).astype(np.uint8)
    current_u8 = (np.clip(last.hudless, 0, 1) * 255 + 0.5).astype(np.uint8)
    thin = thin_mask(generated) & keep
    row = {
        "excess": excess_share(generated, previous_u8, current_u8, ignore),
        "thin": float(thin.sum()) / int(keep.sum()),
        "region": float(keep.mean()),
    }
    row["thin_by_kind"] = by_kind(thin, kinds, keep)
    if request.truth_frame is not None:
        truth = (np.clip(dumps.frame(request.truth_frame).hudless, 0, 1) * 255 + 0.5).astype(np.uint8)
        spurious, share = spurious_share(generated, truth, ignore)
        row["spurious"] = share
        row["spurious_by_kind"] = by_kind(spurious, kinds, keep)
    return row


def summarise(rows: list[dict[str, Any]]) -> dict[str, Any]:
    summary = {}
    for key in ("excess", "thin", "spurious", "region"):
        values = [row[key] for row in rows if key in row]
        if values:
            summary[key] = {"mean": float(np.mean(values)), "max": float(np.max(values)), "n": len(values)}
    for key in ("thin_by_kind", "spurious_by_kind"):
        sets = [row[key] for row in rows if key in row]
        if sets:
            summary[key] = {name: float(np.mean([entry[name] for entry in sets])) for name in KINDS}
    return summary


def main() -> None:
    """CLI: measures wire artefacts of generated frames on recorded dumps.

    Covers live pairs and, with truth, four-frame groups. Prints the summary, optionally writes JSON.
    """
    parser = argparse.ArgumentParser()
    parser.add_argument("--data", required=True, help="folder with dump-*.raw from the burst recorder")
    parser.add_argument("--bench", default=str(DEFAULT_BENCH))
    parser.add_argument("--stride", type=int, default=3, help="measure every n-th pair of consecutive frames")
    parser.add_argument("--no-truth", action="store_true", help="skip the Q..Q+3 ground-truth measurement")
    parser.add_argument("--json")
    arguments = parser.parse_args()
    dumps = DumpDirectory(Path(arguments.data).absolute())
    bench = BenchRunner(executable=Path(arguments.bench))
    frames = dumps.recorded_frames()
    recorded = set(frames)
    live_rows, truth_rows = [], []
    with tempfile.TemporaryDirectory() as temporary_directory:
        directory = Path(temporary_directory)
        for start in frames[:: arguments.stride]:
            if start + 1 in recorded:
                for t in (1 / 3, 2 / 3):
                    request = MeasureRequest(
                        previous=start,
                        current=start + 1,
                        t=t,
                        velocity=dumps.frame(start + 1).velocity,
                        truth_frame=None,
                    )
                    row = measure(dumps, bench, request, directory)
                    live_rows.extend([row] if row is not None else [])
            if not arguments.no_truth and {start + 1, start + 2, start + 3} <= recorded:
                for k, t in ((1, 1 / 3), (2, 2 / 3)):
                    request = MeasureRequest(
                        previous=start,
                        current=start + quad.QUAD_SPAN,
                        t=t,
                        velocity=quad.quad_triplet(dumps, start, k).velocity,
                        truth_frame=start + k,
                    )
                    row = measure(dumps, bench, request, directory)
                    truth_rows.extend([row] if row is not None else [])
    report = {"live": summarise(live_rows), "gap3": summarise(truth_rows), "frames": len(frames)}
    print(json.dumps(report, indent=1))
    if arguments.json:
        Path(arguments.json).write_text(
            json.dumps({"summary": report, "live": live_rows, "gap3": truth_rows}, indent=1)
        )


if __name__ == "__main__":
    main()
