"""Training examples for the learned blend: the three candidate frames, the low-resolution features and the truth.

An example is built by running the production generator (`fg-bench`) on one triplet of a sweep run with debug layers
and cached on disk. It does not train, score or run a network.
"""

import argparse
import tempfile
from collections.abc import Sequence
from dataclasses import dataclass
from pathlib import Path

import numpy as np
from numpy.typing import NDArray

from fgquality.bench import DEFAULT_BENCH, BenchInput, BenchRunner, bench_input
from fgquality.domain import Triplet
from fgquality.dumps import REPOSITORY_ROOT, DumpDirectory
from fgquality.imaging import BYTE_MAX
from fgquality.metrics import triplet_at
from fgquality.quad import quad_triplet
from fgquality.subjects import hero_ring, vertical_edges
from fgquality.sweep_report import read_bursts

FEATURE_STRIDE = 8
FEATURE_CHANNELS = 19
CANDIDATE_COUNT = 3
FLOW_SCALE = 32.0
LAYER_PREVIOUS = 4
LAYER_CURRENT = 5
LAYER_GENERATED = 6
LAYER_KIND = 2
LAYER_STATE = 3
T_CHANNEL = 18
QUAD_SPAN = 3
TRIPLET_SPAN = 2
T_CODE_SCALE = 6
CACHE_DIRECTORY = REPOSITORY_ROOT / "data" / "blend" / f"stride{FEATURE_STRIDE}"
KIND_PALETTE = np.array(
    [(0.05, 0.05, 0.05), (1.0, 0.85, 0.2), (1.0, 0.35, 0.1), (1.0, 0.1, 0.8)],
    dtype=np.float32,
)
HOLE_KINDS = 3


@dataclass(frozen=True, slots=True, kw_only=True)
class BlendSplit:
    """Sweep runs by role. A run is never split: neighbouring frames of one clip look alike."""

    train: tuple[str, ...]
    validation: tuple[str, ...]
    test: tuple[str, ...]

    def __post_init__(self) -> None:
        names = [*self.train, *self.validation, *self.test]
        if len(set(names)) != len(names):
            message = "a run appears in more than one role"
            raise ValueError(message)


DEFAULT_SPLIT = BlendSplit(
    train=("run1", "sweep2", "sweep3"),
    validation=("dawn1", "sweep5"),
    test=("run2", "gallop1"),
)


@dataclass(frozen=True, slots=True)
class Span:
    """Real frames a generated frame sits between: the generator gets `previous` and `current`, the truth is `truth`."""

    previous: int
    current: int
    truth: int

    @property
    def t(self) -> float:
        return (self.truth - self.previous) / (self.current - self.previous)

    @property
    def code(self) -> int:
        return round(self.t * T_CODE_SCALE)


@dataclass(frozen=True, slots=True, kw_only=True, eq=False)
class BlendExample:
    """Candidates (previous, current, generated), their features at 1/8 resolution and the real middle frame.

    `subjects` marks the pixels of the hero outline ring and of thin vertical edges in the real frame.
    """

    run: str
    candidates: NDArray[np.uint8]
    features: NDArray[np.float16]
    truth: NDArray[np.uint8]
    subjects: NDArray[np.bool_]
    span: Span


def box_downsample(image: NDArray[np.float32], stride: int = FEATURE_STRIDE) -> NDArray[np.float32]:
    """Mean over `stride` x `stride` blocks of a height x width x channels image."""
    height, width, channels = image.shape
    blocks = image.reshape(height // stride, stride, width // stride, stride, channels)
    return blocks.mean(axis=(1, 3)).astype(np.float32)


def decode_hole_kinds(debug: NDArray[np.uint8]) -> NDArray[np.float32]:
    """One-hot hole kinds 1..3 (crack, disocclusion, nothing found) from the colour-coded debug layer."""
    colours = debug.astype(np.float32) / BYTE_MAX
    distance = np.linalg.norm(colours[..., None, :] - KIND_PALETTE, axis=-1)
    nearest = distance.argmin(axis=-1)
    return (nearest[..., None] == np.arange(1, HOLE_KINDS + 1)).astype(np.float32)


def blend_features(
    candidates: NDArray[np.uint8],
    flow: NDArray[np.float32],
    kinds: NDArray[np.float32],
    state: NDArray[np.float32],
    t: float,
) -> NDArray[np.float16]:
    """The network input at 1/8 resolution.

    Channels: previous rgb 0-2, current rgb 3-5, generated rgb 6-8, mean |previous - current| 9, mean
    |generated - mean(previous, current)| 10, flow x and y in units of FLOW_SCALE pixels 11-12, hole kinds 13-15,
    fallback weight 16, occlusion weight 17, the moment t of the generated frame 18.
    """
    previous, current, generated = (candidate.astype(np.float32) / BYTE_MAX for candidate in candidates)
    disagreement = np.abs(previous - current).mean(axis=-1, keepdims=True)
    deviation = np.abs(generated - (previous + current) / 2.0).mean(axis=-1, keepdims=True)
    moment = np.full((*flow.shape[:2], 1), t, np.float32)
    full = np.concatenate(
        [previous, current, generated, disagreement, deviation, flow / FLOW_SCALE, kinds, state, moment],
        axis=-1,
    )
    return box_downsample(full).astype(np.float16)


def flip_example(example: BlendExample, *, horizontal: bool, vertical: bool) -> BlendExample:
    """Mirrors an example; the flow channels change sign along each mirrored axis."""
    axes = [axis for axis, flipped in ((1, vertical), (2, horizontal)) if flipped]
    features = example.features.copy()
    if horizontal:
        features[..., 11] = -features[..., 11]
    if vertical:
        features[..., 12] = -features[..., 12]
    feature_axes = tuple(axis - 1 for axis in axes)
    return BlendExample(
        run=example.run,
        candidates=np.flip(example.candidates, axis=tuple(axes)).copy() if axes else example.candidates,
        features=np.flip(features, axis=feature_axes).copy() if axes else features,
        truth=np.flip(example.truth, axis=tuple(axis - 1 for axis in axes)).copy() if axes else example.truth,
        subjects=np.flip(example.subjects, axis=tuple(axis - 1 for axis in axes)).copy() if axes else example.subjects,
        span=example.span,
    )


def burst_spans(first_frame: int) -> list[Span]:
    """The generated frames a burst of four real frames can supply: two at t = 1/2, one each at t = 1/3 and 2/3."""
    return [
        Span(previous=first_frame, current=first_frame + TRIPLET_SPAN, truth=first_frame + 1),
        Span(previous=first_frame + 1, current=first_frame + 1 + TRIPLET_SPAN, truth=first_frame + 2),
        Span(previous=first_frame, current=first_frame + QUAD_SPAN, truth=first_frame + 1),
        Span(previous=first_frame, current=first_frame + QUAD_SPAN, truth=first_frame + 2),
    ]


def span_triplet(dumps: DumpDirectory, span: Span) -> Triplet:
    """The ground-truth triplet (or four-frame group) whose middle frame is `span.truth`."""
    if span.current - span.previous == QUAD_SPAN:
        return quad_triplet(dumps, span.previous, span.truth - span.previous)
    return triplet_at(dumps, span.truth)


def write_bench_input(dumps: DumpDirectory, span: Span, directory: Path) -> BenchInput:
    """The bench's input files for a span; the velocity is the constant-velocity flow over the whole gap.

    That is the game's velocity of the current frame times the number of frames between the two real frames, which is
    what the layer has at run time.
    """
    flow = (span.current - span.previous) * dumps.frame(span.current).velocity
    velocity_path = directory / "velocity.raw"
    flow.astype(np.float16).tofile(velocity_path)
    return bench_input(dumps, span.previous, span.current, velocity_path)


def build_example(run: Path, span: Span, bench: BenchRunner) -> BlendExample:
    """Runs the generator between the span's real frames and collects the candidates and features."""
    dumps = DumpDirectory(run)
    truth = dumps.frame(span.truth)
    flow = ((span.current - span.previous) * dumps.frame(span.current).velocity).astype(np.float32)
    with tempfile.TemporaryDirectory() as directory:
        files = write_bench_input(dumps, span, Path(directory))
        output = Path(directory) / "output.raw"

        def layer(index: int) -> NDArray[np.uint8]:
            return bench.run(files, output=output, t=span.t, layer=index)

        candidates = np.stack([layer(LAYER_PREVIOUS), layer(LAYER_CURRENT), layer(LAYER_GENERATED)])
        kinds = decode_hole_kinds(layer(LAYER_KIND))
        state = layer(LAYER_STATE)[..., :2].astype(np.float32) / BYTE_MAX
    truth_image = np.clip(truth.hudless, 0.0, 1.0)
    return BlendExample(
        run=run.name,
        candidates=candidates,
        features=blend_features(candidates, flow, kinds, state, span.t),
        truth=np.round(truth_image * BYTE_MAX).astype(np.uint8),
        subjects=hero_ring(truth.depth) | vertical_edges(truth_image),
        span=span,
    )


def cache_path(run: str, span: Span, directory: Path = CACHE_DIRECTORY) -> Path:
    return directory / f"{run}-{span.previous}-{span.current}-{span.truth}.npz"


def save_example(example: BlendExample, directory: Path = CACHE_DIRECTORY) -> Path:
    path = cache_path(example.run, example.span, directory)
    path.parent.mkdir(parents=True, exist_ok=True)
    np.savez_compressed(
        path,
        run=example.run,
        span=np.array([example.span.previous, example.span.current, example.span.truth]),
        candidates=example.candidates,
        features=example.features,
        truth=example.truth,
        subjects=example.subjects,
    )
    return path


def load_example(path: Path) -> BlendExample:
    with np.load(path) as stored:
        return BlendExample(
            run=str(stored["run"]),
            span=Span(*(int(value) for value in stored["span"])),
            candidates=stored["candidates"],
            features=stored["features"],
            truth=stored["truth"],
            subjects=stored["subjects"],
        )


def cached_examples(runs: Sequence[str], directory: Path = CACHE_DIRECTORY) -> list[BlendExample]:
    """Every cached example of the named runs, ordered by run and frame."""
    paths = sorted(path for run in runs for path in directory.glob(f"{run}-*.npz"))
    return [load_example(path) for path in paths]


def main() -> None:
    parser = argparse.ArgumentParser(description="Builds the cached training examples of the learned blend.")
    parser.add_argument("runs", nargs="*", type=Path, help="sweep run folders; default: every run of the split")
    parser.add_argument("--bench", type=Path, default=DEFAULT_BENCH)
    arguments = parser.parse_args()
    runs = arguments.runs or [REPOSITORY_ROOT / "data" / "sweep" / name for name in _split_runs(DEFAULT_SPLIT)]
    bench = BenchRunner(executable=arguments.bench)
    for run in runs:
        for burst in read_bursts(run):
            for span in burst_spans(burst.first_frame):
                print(save_example(build_example(run, span, bench)))


def _split_runs(split: BlendSplit) -> tuple[str, ...]:
    return (*split.train, *split.validation, *split.test)
