"""Compares the layer's GPU blend with the PyTorch network on cached examples; it does not train or score quality."""

import argparse
import tempfile
from pathlib import Path

import numpy as np
import torch
from fgquality.bench import DEFAULT_BENCH, BenchRunner
from fgquality.blend_data import DEFAULT_SPLIT, cached_examples, write_bench_input
from fgquality.blend_weights import parse
from fgquality.dumps import DumpDirectory

from fgtrain.evaluate import SWEEP_DIRECTORY, blended_image
from fgtrain.network import BlendNetwork

BLEND_LAYER = 6
DEFAULT_COUNT = 6
TOLERANCE_LEVELS = 2


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--weights", type=Path, required=True)
    parser.add_argument("--sweeps", type=Path, default=SWEEP_DIRECTORY)
    parser.add_argument("--count", type=int, default=DEFAULT_COUNT)
    arguments = parser.parse_args()
    network = BlendNetwork()
    network.load_weights(parse(arguments.weights.read_bytes()))
    network.eval()
    bench = BenchRunner(executable=DEFAULT_BENCH, extra=("--blend", str(arguments.weights)))
    examples = cached_examples(DEFAULT_SPLIT.validation)
    chosen = examples[:: max(len(examples) // arguments.count, 1)][: arguments.count]
    for example in chosen:
        with tempfile.TemporaryDirectory() as directory:
            files = write_bench_input(DumpDirectory(arguments.sweeps / example.run), example.span, Path(directory))
            gpu = bench.run(files, output=Path(directory) / "output.raw", t=example.span.t, layer=BLEND_LAYER)
        reference = blended_image(network, example, torch.device("cpu"))
        difference = np.abs(gpu.astype(np.int16) - reference.astype(np.int16))
        print(
            f"{example.run} {example.span.previous}-{example.span.current} t={example.span.t:.2f} "
            f"max {difference.max()} mean {difference.mean():.4f} "
            f"share above {TOLERANCE_LEVELS}/255: {(difference.max(axis=-1) > TOLERANCE_LEVELS).mean():.5f}"
        )


if __name__ == "__main__":
    main()
