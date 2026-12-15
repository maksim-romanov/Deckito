"""Measures what the burst recorder does to the real-frame cadence, from `frame-clock.bin`, `layer.log` and markers.

Windows are counted in frame indices: the layer's frame counter and the clock's index are the same number. It does not
decide whether an effect matters; it reports each difference next to a placebo noise floor.
"""

import argparse
import enum
import json
import re
from collections import defaultdict
from collections.abc import Mapping, Sequence
from dataclasses import dataclass
from pathlib import Path

import numpy as np

from fgquality import frame_clock

LEAD_FRAMES = 90
BEFORE_FRAMES = 120
DRAIN_FRAMES = 120
SLOW_FRAME_MS = 50.0
MINIMUM_EVENTS = 3
CONFIDENCE_PERCENTILES = (2.5, 97.5)
DEFAULT_RESAMPLES = 10_000
PERCENT = 100.0
P99 = 99.0
ARMED_PATTERN = re.compile(r"record: armed frames (\d+)\.\.\+(\d+)")


class EventKind(enum.Enum):
    RECORDING = "recording"
    PLACEBO = "placebo"


class MarkerKind(enum.Enum):
    CONDITION = "condition"
    PLACEBO = "placebo"


class Phase(enum.Enum):
    BEFORE = "before"
    LEAD = "lead"
    BURST = "burst"
    DRAIN = "drain"


class Metric(enum.Enum):
    MEDIAN_MS = "median ms"
    P99_MS = "p99 ms"
    SLOW_PERCENT = "slow frames %"


COMPARED_PHASES = (Phase.LEAD, Phase.BURST, Phase.DRAIN)


@dataclass(frozen=True, kw_only=True, slots=True)
class Marker:
    frame: int
    kind: MarkerKind
    label: str
    burst_frames: int


@dataclass(frozen=True, kw_only=True, slots=True)
class Event:
    condition: str
    kind: EventKind
    start_frame: int
    burst_frames: int


@dataclass(frozen=True, kw_only=True, slots=True)
class WindowSummary:
    count: int
    median_ms: float
    p99_ms: float
    slow_percent: float


@dataclass(frozen=True, kw_only=True, slots=True)
class Interval:
    low: float
    median: float
    high: float
    count: int


@dataclass(frozen=True, kw_only=True, slots=True)
class GroupKey:
    condition: str
    kind: EventKind
    phase: Phase
    metric: Metric


def parse_armed_bursts(layer_log: str) -> list[tuple[int, int]]:
    """Start frame and length of every burst the layer armed."""
    return [(int(start), int(count)) for start, count in ARMED_PATTERN.findall(layer_log)]


def read_markers(path: Path) -> list[Marker]:
    records = (json.loads(line) for line in path.read_text(encoding="utf-8").splitlines() if line.strip())
    return [
        Marker(
            frame=int(record["frame"]),
            kind=MarkerKind(record["kind"]),
            label=str(record.get("label", "")),
            burst_frames=int(record.get("frames", 0)),
        )
        for record in records
    ]


def phase_range(event: Event, phase: Phase) -> range:
    burst_end = event.start_frame + event.burst_frames
    match phase:
        case Phase.BEFORE:
            return range(event.start_frame - LEAD_FRAMES - BEFORE_FRAMES, event.start_frame - LEAD_FRAMES)
        case Phase.LEAD:
            return range(event.start_frame - LEAD_FRAMES, event.start_frame)
        case Phase.BURST:
            return range(event.start_frame, burst_end)
        case Phase.DRAIN:
            return range(burst_end, burst_end + DRAIN_FRAMES)


def event_span(event: Event) -> range:
    return range(phase_range(event, Phase.BEFORE).start, phase_range(event, Phase.DRAIN).stop)


def condition_for(span: range, condition_markers: Sequence[Marker]) -> str | None:
    """The condition in force for the whole span, or `None` when it changes inside it or none was set yet."""
    if any(span.start < marker.frame < span.stop for marker in condition_markers):
        return None
    earlier = [marker for marker in condition_markers if marker.frame <= span.start]
    return max(earlier, key=lambda marker: marker.frame).label if earlier else None


def build_events(*, markers: Sequence[Marker], armed_bursts: Sequence[tuple[int, int]]) -> list[Event]:
    condition_markers = [marker for marker in markers if marker.kind is MarkerKind.CONDITION]
    candidates = [(EventKind.RECORDING, start, count) for start, count in armed_bursts] + [
        (EventKind.PLACEBO, marker.frame + LEAD_FRAMES, marker.burst_frames)
        for marker in markers
        if marker.kind is MarkerKind.PLACEBO
    ]
    events = []
    for kind, start, count in candidates:
        probe = Event(condition="", kind=kind, start_frame=start, burst_frames=count)
        condition = condition_for(event_span(probe), condition_markers)
        if condition is not None:
            events.append(Event(condition=condition, kind=kind, start_frame=start, burst_frames=count))
    return events


def summarize(series: frame_clock.Intervals, window: range) -> WindowSummary | None:
    selected = series.milliseconds[(series.frames >= window.start) & (series.frames < window.stop)]
    if selected.size == 0:
        return None
    return WindowSummary(
        count=int(selected.size),
        median_ms=float(np.median(selected)),
        p99_ms=float(np.percentile(selected, P99)),
        slow_percent=float(PERCENT * np.mean(selected > SLOW_FRAME_MS)),
    )


def metric_value(summary: WindowSummary, metric: Metric) -> float:
    match metric:
        case Metric.MEDIAN_MS:
            return summary.median_ms
        case Metric.P99_MS:
            return summary.p99_ms
        case Metric.SLOW_PERCENT:
            return summary.slow_percent


def event_effects(series: frame_clock.Intervals, event: Event) -> dict[tuple[Phase, Metric], float]:
    """Each compared phase minus the window before the lead, per metric; phases without frames are left out."""
    before = summarize(series, phase_range(event, Phase.BEFORE))
    if before is None:
        return {}
    effects = {}
    for phase in COMPARED_PHASES:
        after = summarize(series, phase_range(event, phase))
        if after is not None:
            for metric in Metric:
                effects[phase, metric] = metric_value(after, metric) - metric_value(before, metric)
    return effects


def bootstrap_median(values: Sequence[float], *, resamples: int = DEFAULT_RESAMPLES, seed: int = 0) -> Interval | None:
    """Median of the values with a 95 % bootstrap interval; `None` below `MINIMUM_EVENTS` values."""
    if len(values) < MINIMUM_EVENTS:
        return None
    observed = np.asarray(values, dtype=np.float64)
    draws = np.random.default_rng(seed).choice(observed, size=(resamples, observed.size), replace=True)
    low, high = np.percentile(np.median(draws, axis=1), CONFIDENCE_PERCENTILES)
    return Interval(low=float(low), median=float(np.median(observed)), high=float(high), count=int(observed.size))


def collect_run(run_directory: Path) -> dict[GroupKey, list[float]]:
    series = frame_clock.intervals(frame_clock.read_frame_clock(run_directory / "frame-clock.bin"))
    events = build_events(
        markers=read_markers(run_directory / "markers.jsonl"),
        armed_bursts=parse_armed_bursts((run_directory / "layer.log").read_text(encoding="utf-8", errors="replace")),
    )
    groups: dict[GroupKey, list[float]] = defaultdict(list)
    for event in events:
        for (phase, metric), difference in event_effects(series, event).items():
            groups[GroupKey(condition=event.condition, kind=event.kind, phase=phase, metric=metric)].append(difference)
    return groups


def collect_runs(run_directories: Sequence[Path]) -> dict[GroupKey, list[float]]:
    pooled: dict[GroupKey, list[float]] = defaultdict(list)
    for run_directory in run_directories:
        for key, differences in collect_run(run_directory).items():
            pooled[key].extend(differences)
    return pooled


def separated(recording: Interval | None, placebo: Interval | None) -> bool | None:
    """True when the whole recording interval lies above the placebo interval; `None` when either is missing."""
    if recording is None or placebo is None:
        return None
    return recording.low > placebo.high


def format_interval(interval: Interval | None) -> str:
    if interval is None:
        return f"fewer than {MINIMUM_EVENTS} events"
    return f"{interval.median:+.2f} [{interval.low:+.2f}, {interval.high:+.2f}] (n={interval.count})"


def render_report(
    groups: Mapping[GroupKey, Sequence[float]], *, resamples: int = DEFAULT_RESAMPLES, seed: int = 0
) -> str:
    lines = [
        "| condition | phase | metric | recording | placebo | separated |",
        "|---|---|---|---|---|---|",
    ]
    recording_keys = sorted(
        (key for key in groups if key.kind is EventKind.RECORDING),
        key=lambda key: (key.condition, list(Phase).index(key.phase), list(Metric).index(key.metric)),
    )
    for key in recording_keys:
        placebo_key = GroupKey(condition=key.condition, kind=EventKind.PLACEBO, phase=key.phase, metric=key.metric)
        recording = bootstrap_median(groups[key], resamples=resamples, seed=seed)
        placebo = bootstrap_median(groups.get(placebo_key, []), resamples=resamples, seed=seed)
        verdict = {True: "yes", False: "no", None: "-"}[separated(recording, placebo)]
        lines.append(
            f"| {key.condition} | {key.phase.value} | {key.metric.value} | {format_interval(recording)}"
            f" | {format_interval(placebo)} | {verdict} |"
        )
    return "\n".join(lines)


def main() -> None:
    """CLI: pools the runs and prints the recording-versus-placebo table."""
    parser = argparse.ArgumentParser(description="Recorder impact on the real-frame cadence")
    parser.add_argument("--run", action="append", type=Path, required=True, help="a measure-record-impact directory")
    parser.add_argument("--resamples", type=int, default=DEFAULT_RESAMPLES)
    parser.add_argument("--seed", type=int, default=0)
    arguments = parser.parse_args()
    print(render_report(collect_runs(arguments.run), resamples=arguments.resamples, seed=arguments.seed))


if __name__ == "__main__":
    main()
