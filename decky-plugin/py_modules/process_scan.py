"""Finds the running game and the session the layer is loaded into, from /proc and the diagnostics directory.

Does not read profile values or log contents.
"""

import os
import re
from collections.abc import Callable
from pathlib import Path
from typing import TypedDict

from layer_log import diagnostics_directory


class Session(TypedDict):
    """A live process the layer is loaded into, with its profile and log paths."""

    pid: int
    process: str
    profile: str
    log: str


def _alive(pid: int) -> bool:
    return Path(f"/proc/{pid}").exists()


def layer_installed(home: str) -> bool:
    """Whether the layer library and its Vulkan manifest are installed."""
    data = Path(os.environ.get("XDG_DATA_HOME") or Path(home) / ".local" / "share")
    return (data / "deck-framegen" / "libfg_layer.so").is_file() and (
        data / "vulkan" / "implicit_layer.d" / "VkLayer_DECKFG_framegen.json"
    ).is_file()


def profile_path(home: str, process_name: str) -> str:
    """Mirrors the layer: profiles/<executable stem, lower case>.toml."""
    name = process_name.strip()
    stem = (name.rsplit(".", 1)[0] if "." in name else name).lower().replace("/", "_").lstrip(".") or "unknown"
    return str(Path(home) / ".config" / "deck-framegen" / "profiles" / f"{stem}.toml")


def _process_name(pid: int) -> str:
    try:
        with Path(f"/proc/{pid}/comm").open(encoding="utf-8") as handle:
            return handle.read().strip()
    except OSError:
        return ""


def running_session(
    home: str,
    alive: Callable[[int], bool] = _alive,
    process_name: Callable[[int], str] = _process_name,
) -> Session | None:
    """The newest live process the layer is loaded into whose executable has a profile."""
    directory = diagnostics_directory(home)
    if not Path(directory).is_dir():
        return None
    sessions = []
    for entry in Path(directory).iterdir():
        log = entry / "layer.log"
        if entry.name.isdigit() and log.is_file() and alive(int(entry.name)):
            sessions.append((log.stat().st_mtime, int(entry.name), str(log)))
    for _, pid, log in sorted(sessions, reverse=True):
        process = process_name(pid)
        profile = profile_path(home, process)
        if process and Path(profile).is_file():
            return {"pid": pid, "process": process, "profile": profile, "log": log}
    return None


RUNTIME_FOLDERS = ("SteamLinuxRuntime", "Proton", "SteamControllerConfigs")


def game_from_cmdline(text: str) -> str | None:
    """Steam library folder name of the game in a process command line, if any."""
    for match in re.finditer(r"/steamapps/common/([^/\x00]+)/", text):
        folder = str(match.group(1))
        if not folder.startswith(RUNTIME_FOLDERS):
            return folder
    return None


def running_game(proc_root: str = "/proc") -> str | None:
    """Steam library folder name of the first running game found under the process root."""
    for entry in Path(proc_root).iterdir():
        if not entry.name.isdigit():
            continue
        try:
            with (entry / "cmdline").open("rb") as handle:
                text = handle.read().decode("utf-8", errors="replace")
        except OSError:
            continue
        game = game_from_cmdline(text)
        if game is not None:
            return game
    return None
