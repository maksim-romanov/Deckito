"""One row per ground-truth triplet of a speed sweep: what the camera was doing and how the generator scored.

A run folder comes from `tools/deck/capture-speed-sweep.sh` (`markers.jsonl`, `layer.log`, dumps). Each burst of four
real frames gives two triplets. It does not decide what a score means; the rows are for choosing frames to look at.

  uv run fg-sweep-report data/sweep/run1 data/sweep/dawn1 [--extra '--passes 2'] [--json rows.json]
"""

import argparse
import json
import tempfile
from collections.abc import Sequence
from dataclasses import asdict, dataclass
from pathlib import Path

import numpy as np

from fgquality.bench import DEFAULT_BENCH, BenchRunner, bench_input
from fgquality.dumps import DumpDirectory
from fgquality.imaging import BYTE_MAX
from fgquality.metrics import frame_metrics, regions, triplet_at
from fgquality.record_impact import parse_armed_bursts
from fgquality.subjects import subject_errors

SPEED_MARKER = "speed"
TRIPLETS_PER_BURST = 2
GENERATED_MOMENT = 0.5
TABLE_COLUMNS = ("tol_band", "ghost", "smear", "hero_ring", "vertical_edges")


@dataclass(frozen=True, slots=True, kw_only=True)
class Burst:
    """A burst of four real frames recorded while the camera ran at one speed."""

    label: str
    brightness: float
    locomotion: str
    first_frame: int


@dataclass(frozen=True, slots=True, kw_only=True)
class TripletRow:
    run: str
    label: str
    locomotion: str
    brightness: float
    frame: int
    median_speed: float
    tol_band: float
    ghost: float
    smear: float
    hero_ring: float
    vertical_edges: float


def read_bursts(run: Path) -> list[Burst]:
    """Bursts of a run in recording order: each speed marker is paired with the next burst the layer armed."""
    lines = (run / "markers.jsonl").read_text(encoding="utf-8").splitlines()
    markers = [record for record in map(json.loads, filter(str.strip, lines)) if record["kind"] == SPEED_MARKER]
    if not markers:
        return []
    armed = parse_armed_bursts((run / "layer.log").read_text(encoding="utf-8", errors="replace"))
    starts = [start for start, _ in armed if start >= markers[0]["frame"]]
    return [
        Burst(
            label=str(marker["label"]),
            brightness=float(marker.get("brightness", float("nan"))),
            locomotion=str(marker.get("locomotion", "none")),
            first_frame=start,
        )
        for marker, start in zip(markers, starts, strict=False)
    ]


def score_burst(run: Path, burst: Burst, bench: BenchRunner) -> list[TripletRow]:
    """Generates the middle frame of each triplet of the burst with `bench` and scores it."""
    dumps = DumpDirectory(run)
    rows = []
    with tempfile.TemporaryDirectory() as temporary_directory:
        for offset in range(1, TRIPLETS_PER_BURST + 1):
            frame = burst.first_frame + offset
            triplet = triplet_at(dumps, frame)
            velocity_path = Path(temporary_directory) / "velocity.raw"
            triplet.velocity.astype(np.float16).tofile(velocity_path)
            generated = bench.run(
                bench_input(dumps, frame - 1, frame + 1, velocity_path),
                output=Path(temporary_directory) / "output.raw",
                t=GENERATED_MOMENT,
            )
            triplet_regions = regions(triplet)
            metrics, _ = frame_metrics(triplet, generated, triplet_regions)
            subjects = subject_errors(
                triplet.truth,
                generated.astype(np.float32) / BYTE_MAX,
                triplet.truth_depth,
                triplet_regions.valid,
            )
            speed = np.hypot(triplet.truth_velocity[..., 0], triplet.truth_velocity[..., 1])
            rows.append(
                TripletRow(
                    run=run.name,
                    label=burst.label,
                    locomotion=burst.locomotion,
                    brightness=burst.brightness,
                    frame=frame,
                    median_speed=float(np.median(speed)),
                    tol_band=metrics["tol_band"],
                    ghost=metrics["ghost"],
                    smear=metrics["smear"],
                    hero_ring=subjects.hero_ring,
                    vertical_edges=subjects.vertical_edges,
                )
            )
    return rows


def table(rows: Sequence[TripletRow]) -> str:
    """Fixed-width text table, one line per triplet."""
    header = f"{'run':<8}{'step':>5} {'move':<7}{'bright':>7}{'frame':>8}{'|V| px':>8}" + "".join(
        f"{column:>15}" for column in TABLE_COLUMNS
    )
    lines = [
        f"{row.run:<8}{row.label:>5} {row.locomotion:<7}{row.brightness:7.1f}{row.frame:8d}{row.median_speed:8.1f}"
        + "".join(f"{getattr(row, column):15.4f}" for column in TABLE_COLUMNS)
        for row in rows
    ]
    return "\n".join([header, *lines])


def main() -> None:
    """CLI: scores every burst of the given sweep runs and prints one row per triplet."""
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("runs", nargs="+", type=Path)
    parser.add_argument("--bench", type=Path, default=DEFAULT_BENCH)
    parser.add_argument("--extra", default="", help="arguments appended to every fg-bench run, e.g. '--passes 2'")
    parser.add_argument("--json", type=Path)
    arguments = parser.parse_args()
    bench = BenchRunner(executable=arguments.bench, extra=tuple(arguments.extra.split()))
    rows = [row for run in arguments.runs for burst in read_bursts(run) for row in score_burst(run, burst, bench)]
    print(table(rows))
    if arguments.json:
        arguments.json.write_text(json.dumps([asdict(row) for row in rows], indent=1), encoding="utf-8")


if __name__ == "__main__":
    main()
