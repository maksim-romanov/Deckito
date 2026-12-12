"""Golden tests: each tool runs in a subprocess on synthetic dumps and its JSON is compared to a stored file.

Set FG_UPDATE_GOLDEN=1 to rewrite the stored files from the current output. Does not need recorded dumps or fg-bench.
"""

import json
import math
import os
import subprocess
import sys
from pathlib import Path
from typing import Any

import pytest
from conftest import DumpSet

GOLDEN_DIRECTORY = Path(__file__).parent / "golden"
RELATIVE_TOLERANCE = 1e-6
ABSOLUTE_TOLERANCE = 1e-12
VOLATILE_KEYS = {"seconds"}
BUILTINS = "blend50,copy-cur,copy-prev"


def run_tool(
    module: str, arguments: list[str], dumps: DumpSet, output: Path, *, pairs: bool = False
) -> subprocess.CompletedProcess[str]:
    environment = {**os.environ, "FG_DATA": dumps.data_variable}
    if pairs:
        environment["FG_PAIRS"] = str(dumps.pairs_path)
    command = [sys.executable, "-m", f"fgquality.{module}", *arguments, "--json", str(output)]
    return subprocess.run(command, env=environment, capture_output=True, text=True, check=True)


def strip_volatile(value: Any) -> Any:
    if isinstance(value, dict):
        return {key: strip_volatile(item) for key, item in value.items() if key not in VOLATILE_KEYS}
    if isinstance(value, list):
        return [strip_volatile(item) for item in value]
    return value


def assert_matches(actual: Any, expected: Any, location: str = "$") -> None:
    if isinstance(expected, dict):
        assert isinstance(actual, dict), location
        assert set(actual) == set(expected), f"{location}: keys differ"
        for key, item in expected.items():
            assert_matches(actual[key], item, f"{location}.{key}")
    elif isinstance(expected, list):
        assert isinstance(actual, list), location
        assert len(actual) == len(expected), f"{location}: lengths differ"
        for index, item in enumerate(expected):
            assert_matches(actual[index], item, f"{location}[{index}]")
    elif isinstance(expected, float) and math.isnan(expected):
        assert isinstance(actual, float), location
        assert math.isnan(actual), location
    elif isinstance(expected, float):
        assert actual == pytest.approx(expected, rel=RELATIVE_TOLERANCE, abs=ABSOLUTE_TOLERANCE), location
    else:
        assert actual == expected, location


def check_golden(name: str, output: Path, *, record: bool = True) -> Any:
    actual = strip_volatile(json.loads(output.read_text()))
    golden_path = GOLDEN_DIRECTORY / f"{name}.json"
    if record and os.environ.get("FG_UPDATE_GOLDEN") == "1":
        golden_path.write_text(json.dumps(actual, indent=1) + "\n")
    assert_matches(actual, json.loads(golden_path.read_text()))
    return actual


def evaluate_builtin(dumps: DumpSet, output: Path, workers: int) -> None:
    arguments = ["--builtin", BUILTINS, "--workers", str(workers)]
    run_tool("evaluate", arguments, dumps, output, pairs=True)


def test_evaluate_builtins_single_worker(synthetic_dumps: DumpSet, tmp_path: Path) -> None:
    output = tmp_path / "evaluate.json"
    evaluate_builtin(synthetic_dumps, output, workers=1)
    results = check_golden("evaluate_workers1", output)
    assert [result["name"] for result in results] == BUILTINS.split(",")


def test_evaluate_two_workers_equal_single_worker(synthetic_dumps: DumpSet, tmp_path: Path) -> None:
    output = tmp_path / "evaluate.json"
    evaluate_builtin(synthetic_dumps, output, workers=2)
    check_golden("evaluate_workers1", output, record=False)


def test_evaluate_generator_command_with_fake_bench(synthetic_dumps: DumpSet, fake_bench: Path, tmp_path: Path) -> None:
    template = (
        f"{fake_bench} --previous {{prev}} --current {{cur}} --velocity {{vel}} --presented {{pres}} "
        "--depth-previous {dprev} --depth-current {dcur} --output {out} --t 0.5 --iterations 1"
    )
    output = tmp_path / "evaluate-command.json"
    run_tool(
        "evaluate",
        ["--generator-cmd", template, "--name", "fake", "--workers", "1"],
        synthetic_dumps,
        output,
        pairs=True,
    )
    check_golden("evaluate_generator_cmd", output)


def test_wires_on_synthetic_dumps(synthetic_dumps: DumpSet, fake_bench: Path, tmp_path: Path) -> None:
    output = tmp_path / "wires.json"
    arguments = ["--data", str(synthetic_dumps.directory), "--bench", str(fake_bench), "--stride", "3"]
    run_tool("wires", arguments, synthetic_dumps, output)
    report = check_golden("wires", output)
    assert report["summary"]["live"]
    assert report["summary"]["gap3"]


def test_quad_on_packaged_frame_numbers(packaged_dumps: DumpSet, fake_bench: Path, tmp_path: Path) -> None:
    output = tmp_path / "quad.json"
    run_tool("quad", ["--bench", str(fake_bench), "--per-scene", "1"], packaged_dumps, output)
    check_golden("quad", output)


def test_tsweep_on_packaged_frame_numbers(packaged_dumps: DumpSet, fake_bench: Path, tmp_path: Path) -> None:
    output = tmp_path / "tsweep.json"
    run_tool("tsweep", ["--bench", str(fake_bench), "--pairs", "1"], packaged_dumps, output)
    check_golden("tsweep", output)


def test_character_on_packaged_frame_numbers(packaged_dumps: DumpSet, fake_bench: Path, tmp_path: Path) -> None:
    output = tmp_path / "character.json"
    run_tool("character", ["--bench", str(fake_bench), "--per-scene", "1"], packaged_dumps, output)
    check_golden("character", output)
