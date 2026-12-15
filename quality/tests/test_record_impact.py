"""Unit tests for the recorder-impact analysis on synthetic cadence series; no Deck data needed."""

import json
import struct

import numpy as np
from fgquality import frame_clock, record_impact
from fgquality.record_impact import (
    Event,
    EventKind,
    GroupKey,
    Marker,
    MarkerKind,
    Metric,
    Phase,
)

STEADY_MS = 33.0
SLOWDOWN_MS = 10.0
FRAME_COUNT = 4000
EVENT_SPACING = 600
FIRST_START = 400
BURST_FRAMES = 4


def series_with(slow_ranges=(), *, extra_ms=SLOWDOWN_MS):
    milliseconds = np.full(FRAME_COUNT, STEADY_MS)
    for window in slow_ranges:
        milliseconds[window.start - 1 : window.stop - 1] += extra_ms
    return frame_clock.Intervals(frames=np.arange(1, FRAME_COUNT + 1, dtype=np.int64), milliseconds=milliseconds)


def clock_bytes(series):
    stamps = np.concatenate(([0], np.cumsum(np.round(series.milliseconds * 1000)))).astype(np.int64)
    header = frame_clock.MAGIC + struct.pack("<II", frame_clock.RECORD_BYTES, 0) + struct.pack("<QI", 0, 0) + bytes(4)
    records = b"".join(struct.pack("<II", index, int(stamp)) for index, stamp in enumerate(stamps))
    return header + records


def recording_event(start, condition="generation"):
    return Event(condition=condition, kind=EventKind.RECORDING, start_frame=start, burst_frames=BURST_FRAMES)


def condition_marker(frame, label):
    return Marker(frame=frame, kind=MarkerKind.CONDITION, label=label, burst_frames=0)


def placebo_marker(frame):
    return Marker(frame=frame, kind=MarkerKind.PLACEBO, label="", burst_frames=BURST_FRAMES)


def test_armed_bursts_are_read_from_the_layer_log():
    log = "x\nrecord: armed frames 3690..+20 slots=24\nrecord: armed frames 4500..+4 slots=24\n"
    assert record_impact.parse_armed_bursts(log) == [(3690, 20), (4500, 4)]


def test_markers_are_read_from_json_lines(tmp_path):
    path = tmp_path / "markers.jsonl"
    lines = [
        {"frame": 10, "kind": "condition", "label": "generation"},
        {"frame": 900, "kind": "placebo", "frames": 4},
    ]
    path.write_text("\n".join(json.dumps(line) for line in lines) + "\n\n")
    assert record_impact.read_markers(path) == [condition_marker(10, "generation"), placebo_marker(900)]


def test_phases_tile_the_event_without_gaps():
    event = recording_event(1000)
    ranges = [record_impact.phase_range(event, phase) for phase in Phase]
    assert ranges[0] == range(790, 910)
    assert ranges[1] == range(910, 1000)
    assert ranges[2] == range(1000, 1004)
    assert ranges[3] == range(1004, 1124)


def test_a_placebo_marker_becomes_an_event_that_starts_after_the_lead():
    events = record_impact.build_events(
        markers=[condition_marker(0, "generation"), placebo_marker(500)], armed_bursts=[]
    )
    assert events == [Event(condition="generation", kind=EventKind.PLACEBO, start_frame=590, burst_frames=BURST_FRAMES)]


def test_events_that_cross_a_condition_change_or_precede_the_first_one_are_dropped():
    markers = [condition_marker(100, "generation"), condition_marker(1500, "capture-only")]
    events = record_impact.build_events(markers=markers, armed_bursts=[(400, 4), (1400, 4), (1900, 4), (50, 4)])
    assert [(event.condition, event.start_frame) for event in events] == [("generation", 400), ("capture-only", 1900)]


def test_summary_of_an_empty_window_is_none():
    assert record_impact.summarize(series_with(), range(10_000, 10_100)) is None


def test_summary_reports_median_tail_and_slow_share():
    series = series_with([range(100, 110)], extra_ms=40.0)
    summary = record_impact.summarize(series, range(95, 115))
    assert summary is not None
    assert summary.count == 20
    assert summary.median_ms == STEADY_MS + 20.0
    assert summary.slow_percent == 50.0


def test_a_slow_lead_shows_up_as_a_positive_effect_only_in_the_lead():
    event = recording_event(1000)
    effects = record_impact.event_effects(series_with([record_impact.phase_range(event, Phase.LEAD)]), event)
    assert effects[Phase.LEAD, Metric.MEDIAN_MS] == SLOWDOWN_MS
    assert effects[Phase.BURST, Metric.MEDIAN_MS] == 0.0
    assert effects[Phase.DRAIN, Metric.MEDIAN_MS] == 0.0


def test_an_event_without_frames_before_it_has_no_effects():
    assert record_impact.event_effects(series_with(), recording_event(50)) == {}


def test_bootstrap_needs_three_events():
    assert record_impact.bootstrap_median([1.0, 2.0]) is None


def test_bootstrap_is_repeatable_and_brackets_the_median():
    values = [1.0, 2.0, 3.0, 4.0, 10.0]
    first = record_impact.bootstrap_median(values, seed=3)
    assert first == record_impact.bootstrap_median(values, seed=3)
    assert first is not None
    assert first.low <= first.median <= first.high
    assert first.count == len(values)


def test_identical_values_give_a_zero_width_interval():
    interval = record_impact.bootstrap_median([2.0, 2.0, 2.0])
    assert interval is not None
    assert (interval.low, interval.median, interval.high) == (2.0, 2.0, 2.0)


def test_separation_needs_the_recording_interval_wholly_above_the_placebo_one():
    above = record_impact.Interval(low=5.0, median=6.0, high=7.0, count=5)
    placebo = record_impact.Interval(low=-1.0, median=0.0, high=1.0, count=5)
    overlapping = record_impact.Interval(low=0.5, median=2.0, high=3.0, count=5)
    assert record_impact.separated(above, placebo) is True
    assert record_impact.separated(overlapping, placebo) is False
    assert record_impact.separated(None, placebo) is None


def write_run(directory, *, slow_lead_of_recording):
    starts = [FIRST_START + EVENT_SPACING * i for i in range(5)]
    placebo_frames = [start + EVENT_SPACING // 2 for start in starts]
    slow = [record_impact.phase_range(recording_event(start), Phase.LEAD) for start in starts if slow_lead_of_recording]
    (directory / "frame-clock.bin").write_bytes(clock_bytes(series_with(slow)))
    (directory / "layer.log").write_text(
        "".join(f"record: armed frames {start}..+{BURST_FRAMES} slots=4\n" for start in starts)
    )
    markers = [{"frame": 0, "kind": "condition", "label": "generation"}]
    markers += [
        {"frame": frame - record_impact.LEAD_FRAMES, "kind": "placebo", "frames": BURST_FRAMES}
        for frame in placebo_frames
    ]
    (directory / "markers.jsonl").write_text("\n".join(json.dumps(marker) for marker in markers))


def test_a_run_with_slow_leads_separates_from_its_placebo(tmp_path):
    write_run(tmp_path, slow_lead_of_recording=True)
    groups = record_impact.collect_runs([tmp_path])
    key = GroupKey(condition="generation", kind=EventKind.RECORDING, phase=Phase.LEAD, metric=Metric.MEDIAN_MS)
    assert groups[key] == [SLOWDOWN_MS] * 5
    report = record_impact.render_report(groups)
    lead_row = next(line for line in report.splitlines() if "| lead | median ms |" in line)
    assert lead_row.endswith("| yes |")


def test_a_run_without_slowdown_does_not_separate(tmp_path):
    write_run(tmp_path, slow_lead_of_recording=False)
    report = record_impact.render_report(record_impact.collect_runs([tmp_path]))
    lead_row = next(line for line in report.splitlines() if "| lead | median ms |" in line)
    assert lead_row.endswith("| no |")


def test_a_condition_without_placebo_is_reported_without_a_verdict():
    groups = {
        GroupKey(condition="x", kind=EventKind.RECORDING, phase=Phase.LEAD, metric=Metric.MEDIAN_MS): [1.0, 2.0, 3.0]
    }
    row = record_impact.render_report(groups).splitlines()[-1]
    assert "fewer than" in row
    assert row.endswith("| - |")
