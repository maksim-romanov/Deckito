"""Gate tests: the GPU-vs-mirror agreement check catches injected faults and accepts identical output.

Skipped when the recorded dumps are not on this machine; it does not test the GPU itself.
"""

from pathlib import Path

import pytest
from fgref.gpu_match import agreement, mean_motion, mirror_output

DUMPS = Path(__file__).resolve().parents[2] / "data" / "diag" / "142259"
MOVING_PAIR = 8760

pytestmark = pytest.mark.skipif(not DUMPS.exists(), reason="recorded dumps are not available")


def test_gate_pair_is_moving():
    assert mean_motion(str(DUMPS), MOVING_PAIR) >= 2.0


@pytest.mark.parametrize(
    "options",
    [
        {"t": 0.45},
        {"flow_scale": 1.03},
        {"flow_scale": -1.0},
        {"hud_threshold": 0.06},
        {"hud_threshold": 0.04},
    ],
)
def test_gate_catches_injected_fault(options):
    expected = mirror_output(str(DUMPS), MOVING_PAIR)
    assert not agreement(mirror_output(str(DUMPS), MOVING_PAIR, **options), expected).passes()


def test_gate_accepts_identical_output():
    expected = mirror_output(str(DUMPS), MOVING_PAIR)
    assert agreement(expected, expected).passes()
