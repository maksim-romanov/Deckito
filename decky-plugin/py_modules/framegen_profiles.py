"""Reads and writes Deckito profile files and summarises the layer log.

No Decky imports, so it is testable anywhere.
"""

import contextlib
import os
import re
import shutil
import tempfile

LAUNCH_ARGUMENTS = ("DISABLE_GAMESCOPE_WSI=1", "DECKFG_ENABLE=1")
ENABLE_MARKER = "DECKFG_ENABLE=1"

PROFILE_KEYS = {
    "mode": {"off", "present"},
    "real_fps_limit": None,
    "overlay": {"true", "false"},
    "generated_frames": {"1", "2"},
    "auto": {"true", "false"},
    "exact_fill": {"true", "false"},
    "target_fps": None,
}

FACTOR_SETTINGS = {
    2: {"generated_frames": "1", "real_fps_limit": "45"},
    3: {"generated_frames": "2", "real_fps_limit": "30"},
}

TARGET_RANGE = (30, 90)
FIRST_TARGET = 45
REAL_LIMIT_FLOOR = 30
WHOLE_NUMBER = re.compile(r"[0-9]+")


def _whole(values: dict[str, str], key: str) -> int | None:
    text = values.get(key, "")
    return int(text) if WHOLE_NUMBER.fullmatch(text) else None


def factor_of(values: dict[str, str]) -> int:
    """0 when generation is off, otherwise the manual multiplier: 2 or 3."""
    if values.get("mode") != "present":
        return 0
    generated = _whole(values, "generated_frames")
    return 3 if generated is not None and generated >= 2 else 2


def auto_of(values: dict[str, str]) -> bool:
    return values.get("mode") == "present" and values.get("auto") == "true"


def target_of(values: dict[str, str]) -> int:
    value = _whole(values, "target_fps")
    value = TARGET_RANGE[1] if value is None else value
    return min(max(value, TARGET_RANGE[0]), TARGET_RANGE[1])


def real_limit_ceiling(factor: int) -> int:
    """The most real frames per second that 90 Hz can fill at this factor."""
    return 30 if factor == 3 else 45


def real_limit_of(values: dict[str, str]) -> int:
    ceiling = real_limit_ceiling(factor_of(values))
    limit = _whole(values, "real_fps_limit")
    if limit is None or limit == 0:
        return ceiling
    return min(max(limit, REAL_LIMIT_FLOOR), ceiling)


def set_factor(path: str, factor: int) -> None:
    if factor == 0:
        write_values(path, {"mode": "off"})
        return
    if factor not in FACTOR_SETTINGS:
        raise ValueError("factor must be 0, 2 or 3")
    write_values(path, {**FACTOR_SETTINGS[factor], "mode": "present"})


def set_auto(path: str, enabled: bool) -> None:
    """Turning Auto on also turns generation on; turning it off returns to the manual setting."""
    if not enabled:
        write_values(path, {"auto": "false"})
        return
    values = read_profile(path)
    settings = {"auto": "true", "mode": "present"}
    if _whole(values, "target_fps") is None:
        settings["target_fps"] = str(FIRST_TARGET)
    write_values(path, settings)


def set_exact_fill(path: str, enabled: bool) -> None:
    write_values(path, {"exact_fill": "true" if enabled else "false"})


def set_target(path: str, fps: int) -> None:
    low, high = TARGET_RANGE
    write_values(path, {"target_fps": str(min(max(int(fps), low), high))})


def set_real_limit(path: str, fps: int) -> None:
    ceiling = real_limit_ceiling(factor_of(read_profile(path)))
    write_values(path, {"real_fps_limit": str(min(max(int(fps), REAL_LIMIT_FLOOR), ceiling))})


def diagnostics_directory(home: str) -> str:
    return os.path.join(home, ".local", "state", "deck-framegen", "logs")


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


def _check_value(key: str, value: str) -> None:
    if key not in PROFILE_KEYS:
        raise ValueError(f"unsupported key {key}")
    allowed = PROFILE_KEYS[key]
    if allowed is not None and value not in allowed:
        raise ValueError(f"{key} must be one of {sorted(allowed)}")
    if allowed is None and not value.isdigit():
        raise ValueError(f"{key} must be a whole number")


def write_value(path: str, key: str, value: str) -> None:
    write_values(path, {key: value})


def write_values(path: str, values: dict[str, str]) -> None:
    """Sets the keys, keeping every other line, and replaces the file once and atomically."""
    for key, value in values.items():
        _check_value(key, value)
    lines = []
    if os.path.isfile(path):
        with open(path, encoding="utf-8") as handle:
            lines = handle.read().splitlines()
    for key, value in values.items():
        replaced = False
        for index, line in enumerate(lines):
            if line.split("#", 1)[0].split("=", 1)[0].strip() == key and "=" in line:
                lines[index] = f"{key} = {value}"
                replaced = True
        if not replaced:
            lines.append(f"{key} = {value}")
    descriptor, temporary = tempfile.mkstemp(dir=os.path.dirname(os.path.abspath(path)), prefix=".profile-")
    try:
        with os.fdopen(descriptor, "w", encoding="utf-8") as handle:
            handle.write("\n".join(lines) + "\n")
        if os.path.isfile(path):
            shutil.copymode(path, temporary)
            status = os.stat(path)
            with contextlib.suppress(PermissionError):
                os.chown(temporary, status.st_uid, status.st_gid)
        os.replace(temporary, path)
    except BaseException:
        os.unlink(temporary)
        raise


COMMAND_TOKEN = "%command%"
PLAIN_ARGUMENT = re.compile(r"^[\w+=.,:/@%-]+$")
OPERATORS = set(";|&()<>`")
ENVIRONMENT_WORD = re.compile(r"^[A-Za-z_][A-Za-z0-9_]*=")


def _words(text: str) -> list[tuple[str, int, int]] | None:
    """Shell words as (value, start, end) with quotes removed from the value; None when the text is not safe to edit."""
    words: list[tuple[str, int, int]] = []
    index = 0
    while index < len(text):
        if text[index].isspace():
            index += 1
            continue
        start, value = index, ""
        while index < len(text) and not text[index].isspace():
            char = text[index]
            if char in OPERATORS or text.startswith("$(", index):
                return None
            if char in "'\"":
                close = text.find(char, index + 1)
                if close < 0:
                    return None
                quoted = text[index + 1 : close]
                if char == '"' and ("`" in quoted or "$(" in quoted):
                    return None
                value += quoted
                index = close + 1
            elif char == "\\":
                value += text[index + 1 : index + 2]
                index += 2
            else:
                value += char
                index += 1
        words.append((value, start, index))
    return words


def _command_index(text: str, words: list[tuple[str, int, int]]) -> int | None:
    """Index of the unquoted %command% word, if there is one."""
    for index, (_, start, end) in enumerate(words):
        if text[start:end] == COMMAND_TOKEN:
            return index
    return None


def _plain_arguments(text: str) -> bool:
    return all(PLAIN_ARGUMENT.match(word) for word in text.split())


def analyze_launch_option(options: str) -> dict:
    """enabled: the Deckito argument is set; editable: it can be added or removed without guessing."""
    words = _words(options)
    if words is None:
        return {"enabled": ENABLE_MARKER in options.split(), "editable": False}
    occurrences = options.count(COMMAND_TOKEN)
    values = [value for value, _, _ in words]
    if occurrences == 0:
        return {"enabled": False, "editable": _plain_arguments(options)}
    command = _command_index(options, words)
    if occurrences != 1 or command is None:
        return {"enabled": ENABLE_MARKER in values, "editable": False}
    return {"enabled": ENABLE_MARKER in values[:command], "editable": True}


def launch_option_enabled(options: str) -> bool:
    return analyze_launch_option(options)["enabled"]


def set_launch_option(options: str, enabled: bool) -> str | None:
    """Adds or removes only the Deckito arguments, leaving every other character as it was.

    None when the options are too complex to edit safely.
    """
    current = options.strip()
    if not analyze_launch_option(current)["editable"]:
        return None
    words = _words(current) or []
    command = _command_index(current, words)
    if command is None:
        if not enabled:
            return current
        leading = 0
        while leading < len(words) and ENVIRONMENT_WORD.match(words[leading][0]):
            leading += 1
        environment = current[: words[leading - 1][2]] if leading else ""
        arguments = current[words[leading][1] :] if leading < len(words) else ""
        present = {value for value, _, _ in words[:leading]}
        missing = [argument for argument in LAUNCH_ARGUMENTS if argument not in present]
        return " ".join(part for part in (environment, *missing, COMMAND_TOKEN, arguments) if part)
    if enabled:
        present = {value for value, _, _ in words[:command]}
        missing = [argument for argument in LAUNCH_ARGUMENTS if argument not in present]
        return current if not missing else f"{' '.join(missing)} {current}"
    result = current
    for value, start, end in reversed(words[:command]):
        if value in LAUNCH_ARGUMENTS:
            while end < len(result) and result[end].isspace():
                end += 1
            result = result[:start] + result[end:]
    result = result.strip()
    if result.startswith(COMMAND_TOKEN):
        rest = result[len(COMMAND_TOKEN) :]
        if not rest.strip() or (rest[:1].isspace() and _plain_arguments(rest)):
            return rest.strip()
    return result


def _alive(pid: int) -> bool:
    return os.path.exists(f"/proc/{pid}")


def layer_installed(home: str) -> bool:
    data = os.environ.get("XDG_DATA_HOME") or os.path.join(home, ".local", "share")
    return os.path.isfile(os.path.join(data, "deck-framegen", "libfg_layer.so")) and os.path.isfile(
        os.path.join(data, "vulkan", "implicit_layer.d", "VkLayer_DECKFG_framegen.json")
    )


def profile_path(home: str, process_name: str) -> str:
    """Mirrors the layer: profiles/<executable stem, lower case>.toml."""
    name = process_name.strip()
    stem = (name.rsplit(".", 1)[0] if "." in name else name).lower().replace("/", "_").lstrip(".") or "unknown"
    return os.path.join(home, ".config", "deck-framegen", "profiles", f"{stem}.toml")


def _process_name(pid: int) -> str:
    try:
        with open(f"/proc/{pid}/comm", encoding="utf-8") as handle:
            return handle.read().strip()
    except OSError:
        return ""


def running_session(home: str, alive=_alive, process_name=_process_name) -> dict | None:
    """The newest live process the layer is loaded into whose executable has a profile."""
    directory = diagnostics_directory(home)
    if not os.path.isdir(directory):
        return None
    sessions = []
    for name in os.listdir(directory):
        log = os.path.join(directory, name, "layer.log")
        if name.isdigit() and os.path.isfile(log) and alive(int(name)):
            sessions.append((os.path.getmtime(log), int(name), log))
    for _, pid, log in sorted(sessions, reverse=True):
        process = process_name(pid)
        profile = profile_path(home, process)
        if process and os.path.isfile(profile):
            return {"pid": pid, "process": process, "profile": profile, "log": log}
    return None


def _last_p50(text: str, name: str) -> int | None:
    found = re.findall(rf"{name} us: n=\d+ p50=(\d+)", text)
    return int(found[-1]) if found else None


def _tail(log: str, size: int = 20000) -> str:
    with open(log, "rb") as handle:
        handle.seek(0, os.SEEK_END)
        handle.seek(max(0, handle.tell() - size))
        return handle.read().decode("utf-8", errors="replace")


def live_rates(log: str) -> dict[str, float | None]:
    text = _tail(log)
    rates: dict[str, float | None] = {}
    for key, name in (("real_fps", "real interval"), ("shown_fps", "shown interval")):
        micros = _last_p50(text, name)
        rates[key] = round(1_000_000 / micros, 1) if micros else None
    return rates


_LOG_SCAN: dict[str, tuple[int, int | None, int | None]] = {}


def _scan_log(log: str) -> tuple[int | None, int | None]:
    """Reads the log from where the last call stopped: (swapchain generated frames, auto level)."""
    offset, generated, level = _LOG_SCAN.get(log, (0, None, None))
    if os.path.getsize(log) < offset:
        offset, generated, level = 0, None, None
    with open(log, "rb") as handle:
        handle.seek(offset)
        text = handle.read().decode("utf-8", errors="replace")
    complete = text[: text.rfind("\n") + 1]
    for match in re.finditer(r"swapchain result=SUCCESS .*? generated_frames=(\d+)", complete):
        generated = int(match.group(1))
    for match in re.finditer(r"auto: \d+ -> (\d+) generated", complete):
        level = int(match.group(1))
    _LOG_SCAN[log] = (offset + len(complete.encode("utf-8")), generated, level)
    return generated, level


def started_factor(log: str) -> int | None:
    """The multiplier the newest swapchain was created for: 0 when generation was off then."""
    generated, _ = _scan_log(log)
    if generated is None:
        return None
    return generated + 1 if generated else 0


def auto_level(log: str) -> int | None:
    """Generated frames per real frame the stepped auto mode last switched to."""
    return _scan_log(log)[1]


def live_details(log: str) -> dict[str, float | int | None]:
    """Layer health numbers for the status card, read from the end of the layer log."""
    text = _tail(log, 60000)
    hook_micros = _last_p50(text, "present hook cost")
    counters = re.findall(r"present calls (\d+) paired (\d+) degraded (\d+)", text)
    lost = None
    if counters:
        _, paired, degraded = (int(value) for value in counters[-1])
        if len(counters) > 1:
            _, earlier_paired, earlier_degraded = (int(value) for value in counters[-2])
            paired, degraded = paired - earlier_paired, degraded - earlier_degraded
        lost = round(100 * degraded / paired, 1) if paired > 0 else None
    return {
        "hook_ms": round(hook_micros / 1000, 1) if hook_micros else None,
        "lost_percent": lost,
        "started_factor": started_factor(log),
        "auto_level": auto_level(log),
    }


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
