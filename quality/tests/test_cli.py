"""Smoke tests for the benchmark command-line tools and their packaged data. Does not need recorded dumps."""

import json
import subprocess
import sys

import pytest
from fgquality import dumps

TOOL_MODULES = ["evaluate", "quad", "wires", "tsweep", "character"]


@pytest.mark.parametrize("module", TOOL_MODULES)
def test_every_tool_prints_its_usage(module: str) -> None:
    result = subprocess.run(
        [sys.executable, "-m", f"fgquality.{module}", "--help"], capture_output=True, text=True, check=False
    )
    assert result.returncode == 0
    assert "usage:" in result.stdout


def test_packaged_pairs_are_valid_json_with_frames_per_scene() -> None:
    pairs = json.loads(dumps.DEFAULT_PAIRS.read_text())
    assert pairs
    assert all(scene["frames"] for scene in pairs.values())


def test_default_pairs_map_every_scene_to_its_frames() -> None:
    pairs = dumps.load_pairs()
    assert set(pairs) == set(json.loads(dumps.DEFAULT_PAIRS.read_text()))
