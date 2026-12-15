"""Scores the network against the generator on whole runs with the benchmark's metrics.

Both are scored on the generated frame before the HUD and the border fade, against the real middle frame. It does not
train.
"""

import argparse
from collections.abc import Sequence
from dataclasses import dataclass
from pathlib import Path

import numpy as np
import torch
from fgquality.blend_data import DEFAULT_SPLIT, BlendExample, cached_examples, span_triplet
from fgquality.blend_weights import parse
from fgquality.dumps import REPOSITORY_ROOT, DumpDirectory
from fgquality.imaging import BYTE_MAX
from fgquality.metrics import frame_metrics, regions
from fgquality.speckle import speckle
from fgquality.subjects import subject_errors

from fgtrain.data import to_batch
from fgtrain.network import GENERATED_INDEX, BlendNetwork

SWEEP_DIRECTORY = REPOSITORY_ROOT / "data" / "sweep"
METRICS = ("tol_band", "ghost", "smear", "hero_ring", "vertical_edges", "speckle")


@dataclass(frozen=True, slots=True, kw_only=True)
class Scores:
    tol_band: float
    ghost: float
    smear: float
    hero_ring: float
    vertical_edges: float
    speckle: float


@dataclass(frozen=True, slots=True, kw_only=True)
class RunComparison:
    run: str
    frames: int
    generator: Scores
    network: Scores


def score_image(example: BlendExample, image: np.ndarray, sweep_directory: Path = SWEEP_DIRECTORY) -> Scores:
    triplet = span_triplet(DumpDirectory(sweep_directory / example.run), example.span)
    triplet_regions = regions(triplet)
    metrics, _ = frame_metrics(triplet, image, triplet_regions)
    subjects = subject_errors(
        triplet.truth,
        image.astype(np.float32) / BYTE_MAX,
        triplet.truth_depth,
        triplet_regions.valid,
    )
    return Scores(
        tol_band=metrics["tol_band"],
        ghost=metrics["ghost"],
        smear=metrics["smear"],
        hero_ring=subjects.hero_ring,
        vertical_edges=subjects.vertical_edges,
        speckle=speckle(triplet.truth, image.astype(np.float32) / BYTE_MAX),
    )


def blended_image(network: BlendNetwork, example: BlendExample, device: torch.device) -> np.ndarray:
    batch = to_batch([example]).to(device)
    with torch.no_grad():
        image = network.generate(batch.features, batch.candidates)
    return (image[0].permute(1, 2, 0).clamp(0.0, 1.0) * BYTE_MAX).round().byte().cpu().numpy()


def mean_scores(scores: Sequence[Scores]) -> Scores:
    return Scores(**{name: float(np.nanmean([getattr(item, name) for item in scores])) for name in METRICS})


def compare_runs(
    network: BlendNetwork,
    examples: Sequence[BlendExample],
    device: torch.device,
) -> list[RunComparison]:
    """Mean scores of the generator frame and the blended frame, one entry per run."""
    network.eval()
    comparisons = []
    for run, code in sorted({(example.run, example.span.code) for example in examples}):
        chosen = [example for example in examples if (example.run, example.span.code) == (run, code)]
        generator = [score_image(example, example.candidates[GENERATED_INDEX]) for example in chosen]
        blended = [score_image(example, blended_image(network, example, device)) for example in chosen]
        comparisons.append(
            RunComparison(
                run=f"{run} t={chosen[0].span.t:.2f}",
                frames=len(chosen),
                generator=mean_scores(generator),
                network=mean_scores(blended),
            )
        )
    return comparisons


def format_comparison(comparisons: Sequence[RunComparison]) -> str:
    """One line per run and metric: generator value, network value and the relative change."""
    lines = [f"{'run':<16}{'frames':>7}  " + "".join(f"{name:>26}" for name in METRICS)]
    for item in comparisons:
        cells = []
        for name in METRICS:
            before, after = getattr(item.generator, name), getattr(item.network, name)
            change = (after - before) / before * 100.0 if before else float("nan")
            cells.append(f"{before:8.4f}>{after:8.4f} {change:+6.1f}%")
        lines.append(f"{item.run:<16}{item.frames:>7}  " + "".join(f"{cell:>26}" for cell in cells))
    return "\n".join(lines)


def main() -> None:
    parser = argparse.ArgumentParser(description="Scores trained weights against the generator on whole runs.")
    parser.add_argument("--weights", type=Path, required=True)
    parser.add_argument("--runs", choices=["train", "validation", "test"], default="validation")
    arguments = parser.parse_args()
    network = BlendNetwork()
    network.load_weights(parse(arguments.weights.read_bytes()))
    device = torch.device("cpu")
    network.to(device)
    runs = getattr(DEFAULT_SPLIT, arguments.runs)
    print(format_comparison(compare_runs(network, cached_examples(runs), device)))


if __name__ == "__main__":
    main()
