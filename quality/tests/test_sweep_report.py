"""Unit tests for reading a speed-sweep run folder and formatting the rows."""

import json
from pathlib import Path

from fgquality import sweep_report
from fgquality.sweep_report import Burst, TripletRow

FIRST_FRAME = 1000
LAYER_LOG = (
    "record: armed frames 10..+4 slots=24\n"
    f"record: armed frames {FIRST_FRAME}..+4 slots=24\n"
    f"record: armed frames {FIRST_FRAME + 1000}..+4 slots=24\n"
)


def write_run(directory: Path, markers: list[dict[str, object]]) -> Path:
    (directory / "markers.jsonl").write_text("\n".join(json.dumps(marker) for marker in markers) + "\n")
    (directory / "layer.log").write_text(LAYER_LOG)
    return directory


def speed_marker(frame: int, label: str) -> dict[str, object]:
    return {"frame": frame, "kind": "speed", "label": label, "brightness": 80.5, "locomotion": "run"}


def test_each_speed_marker_gets_the_next_burst_armed_after_the_first_marker(tmp_path: Path) -> None:
    run = write_run(tmp_path, [speed_marker(FIRST_FRAME - 50, "24"), speed_marker(FIRST_FRAME + 900, "32")])
    assert sweep_report.read_bursts(run) == [
        Burst(label="24", brightness=80.5, locomotion="run", first_frame=FIRST_FRAME),
        Burst(label="32", brightness=80.5, locomotion="run", first_frame=FIRST_FRAME + 1000),
    ]


def test_a_marker_without_a_burst_is_dropped(tmp_path: Path) -> None:
    markers = [speed_marker(FIRST_FRAME - 50, str(step)) for step in (24, 32, 40)]
    assert len(sweep_report.read_bursts(write_run(tmp_path, markers))) == 2


def test_markers_of_other_kinds_are_ignored(tmp_path: Path) -> None:
    run = write_run(tmp_path, [{"frame": 5, "kind": "condition", "label": "x"}])
    assert sweep_report.read_bursts(run) == []


def test_the_table_has_a_header_and_one_line_per_row() -> None:
    row = TripletRow(
        run="run1",
        label="24",
        locomotion="run",
        brightness=80.5,
        frame=1001,
        median_speed=22.1,
        tol_band=0.05,
        ghost=0.02,
        smear=0.01,
        hero_ring=0.07,
        vertical_edges=0.09,
    )
    lines = sweep_report.table([row, row]).splitlines()
    assert len(lines) == 3
    assert "hero_ring" in lines[0]
    assert "run1" in lines[1]
    assert "22.1" in lines[1]
