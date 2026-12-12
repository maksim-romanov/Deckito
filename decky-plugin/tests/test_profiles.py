"""Tests for the Decky plugin modules: profile files, launch-option editing, layer-log summaries and process scanning.

They touch only temporary directories, never a real Steam or Decky install.
"""

import os
import sys
from pathlib import Path

import pytest

sys.path.insert(0, str(Path(__file__).parent / ".." / "py_modules"))
import launch_options
import layer_log
import process_scan
import profile_files


def test_write_value_replaces_and_keeps_other_lines(tmp_path: Path) -> None:
    path = tmp_path / "rdr2.toml"
    path.write_text("mode = present\nradius = 2  # keep\nreal_fps_limit = 0\n")
    profile_files.write_value(str(path), "real_fps_limit", "45")
    profile_files.write_value(str(path), "mode", "off")
    assert path.read_text() == "mode = off\nradius = 2  # keep\nreal_fps_limit = 45\n"


def test_write_value_appends_missing_key(tmp_path: Path) -> None:
    path = tmp_path / "game.toml"
    profile_files.write_value(str(path), "mode", "present")
    assert profile_files.read_profile(str(path)) == {"mode": "present"}


def test_write_value_ignores_a_planted_temp_symlink_and_keeps_mode(tmp_path: Path) -> None:
    victim = tmp_path / "victim"
    victim.write_text("untouched")
    (tmp_path / "rdr2.toml.tmp").symlink_to(victim)
    path = tmp_path / "rdr2.toml"
    path.write_text("mode = present\n")
    path.chmod(0o640)
    profile_files.write_value(str(path), "mode", "off")
    assert victim.read_text() == "untouched"
    assert path.read_text() == "mode = off\n"
    assert path.stat().st_mode & 0o777 == 0o640
    assert sorted(entry.name for entry in tmp_path.iterdir()) == ["rdr2.toml", "rdr2.toml.tmp", "victim"]


@pytest.mark.parametrize(("key", "value"), [("mode", "on"), ("real_fps_limit", "-1"), ("radius", "3")])
def test_write_value_rejects_bad_input(tmp_path: Path, key: str, value: str) -> None:
    with pytest.raises(ValueError, match=key):
        profile_files.write_value(str(tmp_path / "x.toml"), key, value)


def test_live_rates_use_the_latest_window(tmp_path: Path) -> None:
    log = tmp_path / "layer.log"
    log.write_text(
        "frame 600: real interval us: n=600 p50=20000 p95=1 p99=1 max=1\n"
        "frame 1200: real interval us: n=600 p50=25000 p95=1 p99=1 max=1\n"
        "frame 1200: shown interval us: n=1200 p50=12500 p95=1 p99=1 max=1\n"
    )
    assert layer_log.live_rates(str(log)) == {"real_fps": 40.0, "shown_fps": 80.0}


def test_running_session_needs_a_live_process_with_a_profile(tmp_path: Path) -> None:
    home = tmp_path
    for pid in (101, 102, 103):
        (home / ".local" / "state" / "deck-framegen" / "logs" / str(pid)).mkdir(parents=True)
        (home / ".local" / "state" / "deck-framegen" / "logs" / str(pid) / "layer.log").write_text(
            "next layer below (device): x\n"
        )
    profiles_dir = home / ".config" / "deck-framegen" / "profiles"
    profiles_dir.mkdir(parents=True)
    (profiles_dir / "rdr2.toml").write_text("mode = present\n")
    names = {101: "RDR2.exe", 102: "CrGpuMain", 103: "RDR2.exe"}
    session = process_scan.running_session(str(home), alive=lambda pid: pid != 103, process_name=names.__getitem__)
    assert session is not None
    assert session["pid"] == 101
    assert session["profile"].endswith("profiles/rdr2.toml")
    assert process_scan.running_session(str(home), alive=lambda pid: pid == 102, process_name=names.__getitem__) is None


def test_game_from_cmdline_skips_runtime_folders(tmp_path: Path) -> None:
    assert (
        process_scan.game_from_cmdline("Z:\\x00/home/deck/.steam/steamapps/common/Red Dead Redemption 2/RDR2.exe")
        == "Red Dead Redemption 2"
    )
    assert process_scan.game_from_cmdline("steam") is None
    proc = tmp_path / "123"
    proc.mkdir()
    (proc / "cmdline").write_bytes(
        b"/x/steamapps/common/Proton 9/proton\x00run\x00/x/steamapps/common/Hogwarts Legacy/Game.exe"
    )
    assert process_scan.running_game(str(tmp_path)) == "Hogwarts Legacy"


def test_overlay_flag_is_a_boolean_key(tmp_path: Path) -> None:
    path = tmp_path / "rdr2.toml"
    path.write_text("mode = present\n")
    profile_files.write_value(str(path), "overlay", "true")
    assert profile_files.read_profile(str(path))["overlay"] == "true"
    with pytest.raises(ValueError, match="overlay"):
        profile_files.write_value(str(path), "overlay", "yes")


ARGUMENTS = "DISABLE_GAMESCOPE_WSI=1 DECKFG_ENABLE=1"


@pytest.mark.parametrize(
    ("before", "after"),
    [
        ("", f"{ARGUMENTS} %command%"),
        ("%command%", f"{ARGUMENTS} %command%"),
        ("PROTON_NO_NTSYNC=1 %command%", f"{ARGUMENTS} PROTON_NO_NTSYNC=1 %command%"),
        ("mako-run %command%", f"{ARGUMENTS} mako-run %command%"),
        ("-windowed", f"{ARGUMENTS} %command% -windowed"),
        ('NAME="two  spaces" %command% -x', f'{ARGUMENTS} NAME="two  spaces" %command% -x'),
        ("DISABLE_GAMESCOPE_WSI=1 %command%", "DECKFG_ENABLE=1 DISABLE_GAMESCOPE_WSI=1 %command%"),
    ],
)
def test_adding_keeps_everything_else(before: str, after: str) -> None:
    assert launch_options.set_launch_option(before, enabled=True) == after
    assert launch_options.launch_option_enabled(after)


@pytest.mark.parametrize(
    ("before", "after"),
    [
        (f"{ARGUMENTS} %command%", ""),
        (f"{ARGUMENTS} PROTON_NO_NTSYNC=1 %command%", "PROTON_NO_NTSYNC=1 %command%"),
        (f"{ARGUMENTS} mako-run %command%", "mako-run %command%"),
        (f"{ARGUMENTS} %command% -windowed", "-windowed"),
        (f'{ARGUMENTS} NAME="two  spaces" %command%', 'NAME="two  spaces" %command%'),
        ("mako-run %command%", "mako-run %command%"),
        ("-windowed", "-windowed"),
    ],
)
def test_removing_keeps_everything_else(before: str, after: str) -> None:
    assert launch_options.set_launch_option(before, enabled=False) == after
    assert not launch_options.launch_option_enabled(after)


@pytest.mark.parametrize(
    "options",
    [
        "FOO=1 %command% && echo done",
        "(FOO=1 %command%)",
        "$(whoami) %command%",
        '"unbalanced %command%',
        "%command% %command%",
        '"%command%"',
        "-name 'two words'",
    ],
)
def test_complex_options_are_left_alone(options: str) -> None:
    assert launch_options.set_launch_option(options, enabled=True) is None
    assert launch_options.set_launch_option(options, enabled=False) is None
    assert launch_options.analyze_launch_option(options)["editable"] is False


def test_adding_twice_and_round_trip() -> None:
    once = launch_options.set_launch_option("PROTON_LOG=1 %command%", enabled=True)
    assert once is not None
    assert launch_options.set_launch_option(once, enabled=True) == once
    assert launch_options.set_launch_option(once, enabled=False) == "PROTON_LOG=1 %command%"


def test_marker_after_command_does_not_count_as_enabled() -> None:
    assert not launch_options.launch_option_enabled("%command% DECKFG_ENABLE=1")


def test_environment_words_stay_before_command_when_there_is_no_command() -> None:
    assert (
        launch_options.set_launch_option("PROTON_NO_NTSYNC=1", enabled=True)
        == "PROTON_NO_NTSYNC=1 DISABLE_GAMESCOPE_WSI=1 DECKFG_ENABLE=1 %command%"
    )


def test_existing_environment_word_is_not_duplicated() -> None:
    assert (
        launch_options.set_launch_option("PROTON_NO_NTSYNC=1 DISABLE_GAMESCOPE_WSI=1", enabled=True)
        == "PROTON_NO_NTSYNC=1 DISABLE_GAMESCOPE_WSI=1 DECKFG_ENABLE=1 %command%"
    )


def test_plain_game_arguments_go_after_command_and_environment_words_before() -> None:
    assert (
        launch_options.set_launch_option("FOO=1 -windowed -fullscreen", enabled=True)
        == "FOO=1 DISABLE_GAMESCOPE_WSI=1 DECKFG_ENABLE=1 %command% -windowed -fullscreen"
    )


def test_removing_keeps_other_environment_words() -> None:
    assert (
        launch_options.set_launch_option(
            "PROTON_NO_NTSYNC=1 DISABLE_GAMESCOPE_WSI=1 DECKFG_ENABLE=1 %command%", enabled=False
        )
        == "PROTON_NO_NTSYNC=1 %command%"
    )


def test_factor_round_trip(tmp_path: Path) -> None:
    path = tmp_path / "rdr2.toml"
    path.write_text("mode = off\noverlay = true\n")
    profile_files.set_factor(str(path), 3)
    values = profile_files.read_profile(str(path))
    assert (values["mode"], values["generated_frames"], values["real_fps_limit"]) == ("present", "2", "30")
    assert profile_files.factor_of(values) == 3
    profile_files.set_factor(str(path), 2)
    assert profile_files.factor_of(profile_files.read_profile(str(path))) == 2
    assert profile_files.read_profile(str(path))["real_fps_limit"] == "45"
    profile_files.set_factor(str(path), 0)
    assert profile_files.factor_of(profile_files.read_profile(str(path))) == 0
    assert profile_files.read_profile(str(path))["overlay"] == "true"
    with pytest.raises(ValueError, match="factor must be 0, 2 or 3"):
        profile_files.set_factor(str(path), 4)


def test_live_details_and_started_factor(tmp_path: Path) -> None:
    log = tmp_path / "layer.log"
    log.write_text(
        "swapchain result=SUCCESS 1280x800 images=9 generated_frames=1\n"
        "swapchain result=SUCCESS 1280x800 images=13 generated_frames=2\n"
        "frame 600: present calls 600 paired 590 degraded 12 direct 0\n"
        "frame 600: present hook cost us: n=600 p50=14200 p95=18000\n"
    )
    assert layer_log.started_factor(str(log)) == 3
    details = layer_log.live_details(str(log))
    assert details == {"hook_ms": 14.2, "lost_percent": 2.0, "started_factor": 3, "auto_level": None}
    log.write_text("swapchain result=SUCCESS 1280x800 images=4 generated_frames=0\n")
    assert layer_log.started_factor(str(log)) == 0
    log.write_text("nothing here\n")
    assert layer_log.started_factor(str(log)) is None


def test_factor_is_written_in_one_replace_and_clamped_like_the_layer(
    tmp_path: Path, monkeypatch: pytest.MonkeyPatch
) -> None:
    path = tmp_path / "game.toml"
    path.write_text("mode = off\nreal_fps_limit = 99\n")
    replaces = []
    real_replace = os.replace
    monkeypatch.setattr(os, "replace", lambda source, target: (replaces.append(target), real_replace(source, target)))
    profile_files.set_factor(str(path), 3)
    assert len(replaces) == 1
    assert profile_files.factor_of({"mode": "present", "generated_frames": "9"}) == 3
    assert profile_files.factor_of({"mode": "present", "generated_frames": "0"}) == 2


def test_lost_percent_follows_the_latest_window(tmp_path: Path) -> None:
    log = tmp_path / "layer.log"
    log.write_text(
        "frame 600: present calls 600 paired 590 degraded 50 direct 0\n"
        "frame 1200: present calls 1200 paired 1190 degraded 56 direct 0\n"
    )
    assert layer_log.live_details(str(log))["lost_percent"] == 1.0


def test_auto_target_and_limits_keep_the_manual_choice(tmp_path: Path) -> None:
    path = tmp_path / "game.toml"
    profile_files.set_factor(str(path), 3)
    profile_files.set_auto(str(path), enabled=True)
    profile_files.set_target(str(path), 500)
    values = profile_files.read_profile(str(path))
    assert profile_files.auto_of(values)
    assert profile_files.target_of(values) == 90
    assert profile_files.factor_of(values) == 3
    profile_files.set_target(str(path), 45)
    profile_files.set_exact_fill(str(path), enabled=True)
    profile_files.set_auto(str(path), enabled=False)
    values = profile_files.read_profile(str(path))
    assert not profile_files.auto_of(values)
    assert profile_files.target_of(values) == 45
    assert values["exact_fill"] == "true"
    assert profile_files.factor_of(values) == 3
    profile_files.set_real_limit(str(path), 5)
    assert profile_files.real_limit_of(profile_files.read_profile(str(path))) == profile_files.REAL_LIMIT_FLOOR


def test_auto_level_follows_the_log(tmp_path: Path) -> None:
    log = tmp_path / "layer.log"
    log.write_text("auto: 2 -> 1 generated at 49.0 natural fps, target 90 (switch 1)\n")
    assert layer_log.auto_level(str(log)) == 1
    with log.open("a") as handle:
        handle.write("auto: 1 -> 0 generated at 95.0 natural fps, target 90 (switch 2)\n")
    assert layer_log.auto_level(str(log)) == 0


def test_turning_auto_off_keeps_the_manual_setting_and_the_first_target_is_gentle(tmp_path: Path) -> None:
    path = tmp_path / "game.toml"
    profile_files.set_factor(str(path), 0)
    profile_files.set_auto(str(path), enabled=True)
    values = profile_files.read_profile(str(path))
    assert values["mode"] == "present"
    assert values["target_fps"] == "45"
    profile_files.set_target(str(path), 60)
    profile_files.set_auto(str(path), enabled=False)
    profile_files.set_auto(str(path), enabled=True)
    assert profile_files.target_of(profile_files.read_profile(str(path))) == 60
    profile_files.set_factor(str(path), 0)
    profile_files.set_auto(str(path), enabled=False)
    assert profile_files.read_profile(str(path))["mode"] == "off"


def test_real_limit_never_exceeds_what_the_screen_can_fill(tmp_path: Path) -> None:
    path = tmp_path / "game.toml"
    profile_files.set_factor(str(path), 3)
    profile_files.set_real_limit(str(path), 45)
    assert profile_files.real_limit_of(profile_files.read_profile(str(path))) == 30
    profile_files.set_real_limit(str(path), 20)
    assert profile_files.real_limit_of(profile_files.read_profile(str(path))) == 30
    profile_files.set_factor(str(path), 2)
    profile_files.set_real_limit(str(path), 35)
    assert profile_files.real_limit_of(profile_files.read_profile(str(path))) == 35
    profile_files.set_factor(str(path), 2)
    assert profile_files.real_limit_of(profile_files.read_profile(str(path))) == 45
    assert profile_files.real_limit_of({"mode": "present", "generated_frames": "2", "real_fps_limit": "60"}) == 30
    assert profile_files.real_limit_of({"mode": "off"}) == 45


def test_garbage_numbers_do_not_crash_the_state() -> None:
    values = {"mode": "present", "target_fps": "\u00b2", "real_fps_limit": "\u00b2", "generated_frames": "\u00b2"}
    assert profile_files.target_of(values) == 90
    assert profile_files.real_limit_of(values) == 45
    assert profile_files.factor_of(values) == 2
