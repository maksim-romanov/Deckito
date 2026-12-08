"""Reads and writes deck-framegen profile files and summarises the layer log. No Decky imports, so it is testable anywhere."""

import os
import re

PROFILE_KEYS = {"mode": {"off", "dry", "present"}, "real_fps_limit": None}


def diagnostics_directory(home: str) -> str:
    return os.path.join(home, "deckfg-diag")


def read_profile(path: str) -> dict[str, str]:
    values: dict[str, str] = {}
    if not os.path.isfile(path):
        return values
    with open(path, encoding="utf-8") as handle:
        for line in handle:
            line = line.split("#", 1)[0].strip()
            if "=" in line:
                key, value = line.split("=", 1)
                values[key.strip()] = value.strip().strip('"')
    return values


def write_value(path: str, key: str, value: str) -> None:
    """Sets one key, keeping every other line, and replaces the file atomically."""
    if key not in PROFILE_KEYS:
        raise ValueError(f"unsupported key {key}")
    allowed = PROFILE_KEYS[key]
    if allowed is not None and value not in allowed:
        raise ValueError(f"{key} must be one of {sorted(allowed)}")
    if allowed is None and not value.isdigit():
        raise ValueError(f"{key} must be a whole number")
    lines = []
    if os.path.isfile(path):
        with open(path, encoding="utf-8") as handle:
            lines = handle.read().splitlines()
    replaced = False
    for index, line in enumerate(lines):
        if line.split("#", 1)[0].split("=", 1)[0].strip() == key and "=" in line:
            lines[index] = f"{key} = {value}"
            replaced = True
    if not replaced:
        lines.append(f"{key} = {value}")
    temporary = path + ".tmp"
    with open(temporary, "w", encoding="utf-8") as handle:
        handle.write("\n".join(lines) + "\n")
    os.replace(temporary, path)


def _alive(pid: int) -> bool:
    return os.path.exists(f"/proc/{pid}")


def running_session(home: str, alive=_alive) -> dict | None:
    """The newest layer log whose process is still alive and has a game profile."""
    directory = diagnostics_directory(home)
    if not os.path.isdir(directory):
        return None
    sessions = []
    for name in os.listdir(directory):
        log = os.path.join(directory, name, "layer.log")
        if name.isdigit() and os.path.isfile(log) and alive(int(name)):
            sessions.append((os.path.getmtime(log), int(name), log))
    for _, pid, log in sorted(sessions, reverse=True):
        with open(log, encoding="utf-8", errors="replace") as handle:
            header = handle.readline()
        match = re.search(r"process=(\S+) profile=(\S+)", header)
        if match:
            return {"pid": pid, "process": match.group(1), "profile": match.group(2), "log": log}
    return None


def _last_p50(text: str, name: str) -> int | None:
    found = re.findall(rf"{name} us: n=\d+ p50=(\d+)", text)
    return int(found[-1]) if found else None


def live_rates(log: str) -> dict[str, float | None]:
    with open(log, encoding="utf-8", errors="replace") as handle:
        text = handle.read()[-20000:]
    rates: dict[str, float | None] = {}
    for key, name in (("real_fps", "real interval"), ("shown_fps", "shown interval")):
        micros = _last_p50(text, name)
        rates[key] = round(1_000_000 / micros, 1) if micros else None
    return rates


RUNTIME_FOLDERS = ("SteamLinuxRuntime", "Proton", "SteamControllerConfigs")


def game_from_cmdline(text: str) -> str | None:
    """Steam library folder name of the game in a process command line, if any."""
    for match in re.finditer(r"/steamapps/common/([^/\x00]+)/", text):
        if not match.group(1).startswith(RUNTIME_FOLDERS):
            return match.group(1)
    return None


def running_game(proc_root: str = "/proc") -> str | None:
    for name in os.listdir(proc_root):
        if not name.isdigit():
            continue
        try:
            with open(os.path.join(proc_root, name, "cmdline"), "rb") as handle:
                text = handle.read().decode("utf-8", errors="replace")
        except OSError:
            continue
        game = game_from_cmdline(text)
        if game:
            return game
    return None
