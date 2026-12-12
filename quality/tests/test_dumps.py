"""Round-trip tests for DumpDirectory on a tiny dump written by the test."""

from pathlib import Path

import numpy as np
import pytest
from conftest import encode_b10g11r11
from fgquality.dumps import DumpDirectory, load_pairs

HEIGHT = 24
WIDTH = 32
FRAME_INDEX = 7
ENCODING_TOLERANCE = 0.02


def write_dump(directory: Path, frame_index: int) -> dict[str, np.ndarray]:
    rng = np.random.default_rng(frame_index)
    hudless = rng.uniform(0.0, 1.0, (HEIGHT, WIDTH, 3)).astype(np.float32)
    velocity = rng.uniform(-8.0, 8.0, (HEIGHT, WIDTH, 2)).astype(np.float16)
    depth = rng.uniform(0.0, 1.0, (HEIGHT, WIDTH)).astype(np.float32)
    swapchain = rng.integers(0, 256, (HEIGHT, WIDTH, 4), dtype=np.uint8)
    content = {"copy_hudless": encode_b10g11r11(hudless), "copy_velocity": velocity, "copy_depth": depth}
    content["swapchain"] = swapchain
    for kind, array in content.items():
        array.tofile(directory / f"dump-{frame_index:06d}-{kind}.raw")
    return {"hudless": hudless, "velocity": velocity, "depth": depth, "swapchain": swapchain}


def test_a_dump_round_trips_through_the_directory(tmp_path: Path) -> None:
    written = write_dump(tmp_path, FRAME_INDEX)
    frame = DumpDirectory(tmp_path, height=HEIGHT, width=WIDTH).frame(FRAME_INDEX)
    assert frame.hudless.shape == (HEIGHT, WIDTH, 3)
    assert frame.hudless == pytest.approx(written["hudless"], abs=ENCODING_TOLERANCE)
    assert (frame.velocity == written["velocity"].astype(np.float32)).all()
    assert (frame.depth == written["depth"]).all()
    assert (frame.swapchain == written["swapchain"][..., [2, 1, 0]]).all()


def test_path_names_the_dump_file(tmp_path: Path) -> None:
    dumps = DumpDirectory(tmp_path)
    assert dumps.path(12, "copy_depth") == tmp_path / "dump-000012-copy_depth.raw"


def test_frames_are_cached_per_directory(tmp_path: Path) -> None:
    write_dump(tmp_path, FRAME_INDEX)
    dumps = DumpDirectory(tmp_path, height=HEIGHT, width=WIDTH)
    assert dumps.frame(FRAME_INDEX) is dumps.frame(FRAME_INDEX)


def test_a_missing_dump_raises(tmp_path: Path) -> None:
    with pytest.raises(FileNotFoundError):
        DumpDirectory(tmp_path, height=HEIGHT, width=WIDTH).frame(1)


def test_recorded_frames_lists_hudless_dumps_in_order(tmp_path: Path) -> None:
    for frame_index in (9, 4):
        write_dump(tmp_path, frame_index)
    assert DumpDirectory(tmp_path, height=HEIGHT, width=WIDTH).recorded_frames() == [4, 9]


def test_load_pairs_filters_scenes(tmp_path: Path) -> None:
    pairs_path = tmp_path / "pairs.json"
    pairs_path.write_text('{"a": {"frames": [1, 2]}, "b": {"frames": [5]}}')
    assert load_pairs(pairs_path) == {"a": [1, 2], "b": [5]}
    assert load_pairs(pairs_path, ["b"]) == {"b": [5]}
