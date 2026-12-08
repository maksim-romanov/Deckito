import os
import sys

import pytest

sys.path.insert(0, os.path.join(os.path.dirname(__file__), "..", "py_modules"))
import framegen_profiles as profiles


def test_write_value_replaces_and_keeps_other_lines(tmp_path):
    path = tmp_path / "rdr2.toml"
    path.write_text("mode = present\nradius = 2  # keep\nreal_fps_limit = 0\n")
    profiles.write_value(str(path), "real_fps_limit", "45")
    profiles.write_value(str(path), "mode", "off")
    assert path.read_text() == "mode = off\nradius = 2  # keep\nreal_fps_limit = 45\n"


def test_write_value_appends_missing_key(tmp_path):
    path = tmp_path / "game.toml"
    profiles.write_value(str(path), "mode", "present")
    assert profiles.read_profile(str(path)) == {"mode": "present"}


@pytest.mark.parametrize("key,value", [("mode", "on"), ("real_fps_limit", "-1"), ("radius", "3")])
def test_write_value_rejects_bad_input(tmp_path, key, value):
    with pytest.raises(ValueError):
        profiles.write_value(str(tmp_path / "x.toml"), key, value)


def test_live_rates_use_the_latest_window(tmp_path):
    log = tmp_path / "layer.log"
    log.write_text(
        "frame 600: real interval us: n=600 p50=20000 p95=1 p99=1 max=1\n"
        "frame 1200: real interval us: n=600 p50=25000 p95=1 p99=1 max=1\n"
        "frame 1200: shown interval us: n=1200 p50=12500 p95=1 p99=1 max=1\n")
    assert profiles.live_rates(str(log)) == {"real_fps": 40.0, "shown_fps": 80.0}


def test_running_session_needs_a_live_process_with_a_profile(tmp_path):
    home = tmp_path
    for pid in (101, 102, 103):
        (home / "deckfg-diag" / str(pid)).mkdir(parents=True)
        (home / "deckfg-diag" / str(pid) / "layer.log").write_text("next layer below (device): x\n")
    profiles_dir = home / ".config" / "deck-framegen" / "profiles"
    profiles_dir.mkdir(parents=True)
    (profiles_dir / "rdr2.toml").write_text("mode = present\n")
    names = {101: "RDR2.exe", 102: "CrGpuMain", 103: "RDR2.exe"}
    session = profiles.running_session(str(home), alive=lambda pid: pid != 103, process_name=names.get)
    assert session["pid"] == 101 and session["profile"].endswith("profiles/rdr2.toml")
    assert profiles.running_session(str(home), alive=lambda pid: pid == 102, process_name=names.get) is None


def test_game_from_cmdline_skips_runtime_folders(tmp_path):
    assert profiles.game_from_cmdline("Z:\\x00/home/deck/.steam/steamapps/common/Red Dead Redemption 2/RDR2.exe") == "Red Dead Redemption 2"
    assert profiles.game_from_cmdline("steam") is None
    proc = tmp_path / "123"
    proc.mkdir()
    (proc / "cmdline").write_bytes(b"/x/steamapps/common/Proton 9/proton\x00run\x00/x/steamapps/common/Hogwarts Legacy/Game.exe")
    assert profiles.running_game(str(tmp_path)) == "Hogwarts Legacy"


def test_overlay_flag_is_a_boolean_key(tmp_path):
    path = tmp_path / "rdr2.toml"
    path.write_text("mode = present\n")
    profiles.write_value(str(path), "overlay", "true")
    assert profiles.read_profile(str(path))["overlay"] == "true"
    with pytest.raises(ValueError):
        profiles.write_value(str(path), "overlay", "yes")
