"""Deckito profile files: reads key/value profiles and replaces them atomically.

Does not know where profiles live or which process uses them.
"""

import contextlib
import os
import re
import shutil
import tempfile
from pathlib import Path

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


MANUAL_FACTOR_TRIPLE = 3


GENERATED_FRAMES_FOR_TRIPLE = 2


WHOLE_NUMBER = re.compile(r"[0-9]+")


def _whole(values: dict[str, str], key: str) -> int | None:
    text = values.get(key, "")
    return int(text) if WHOLE_NUMBER.fullmatch(text) else None


def factor_of(values: dict[str, str]) -> int:
    """0 when generation is off, otherwise the manual multiplier: 2 or 3."""
    if values.get("mode") != "present":
        return 0
    generated = _whole(values, "generated_frames")
    return MANUAL_FACTOR_TRIPLE if generated is not None and generated >= GENERATED_FRAMES_FOR_TRIPLE else 2


def auto_of(values: dict[str, str]) -> bool:
    """Whether Auto mode is on."""
    return values.get("mode") == "present" and values.get("auto") == "true"


def target_of(values: dict[str, str]) -> int:
    """The Auto target frame rate, clamped to its range."""
    value = _whole(values, "target_fps")
    value = TARGET_RANGE[1] if value is None else value
    return min(max(value, TARGET_RANGE[0]), TARGET_RANGE[1])


def real_limit_ceiling(factor: int) -> int:
    """The most real frames per second that 90 Hz can fill at this factor."""
    return 30 if factor == MANUAL_FACTOR_TRIPLE else 45


def real_limit_of(values: dict[str, str]) -> int:
    """The real frame rate limit, clamped to what the factor can fill."""
    ceiling = real_limit_ceiling(factor_of(values))
    limit = _whole(values, "real_fps_limit")
    if limit is None or limit == 0:
        return ceiling
    return min(max(limit, REAL_LIMIT_FLOOR), ceiling)


def set_factor(path: str, factor: int) -> None:
    """Sets generation off (0) or the manual multiplier (2 or 3); raises ValueError otherwise."""
    if factor == 0:
        write_values(path, {"mode": "off"})
        return
    if factor not in FACTOR_SETTINGS:
        msg = "factor must be 0, 2 or 3"
        raise ValueError(msg)
    write_values(path, {**FACTOR_SETTINGS[factor], "mode": "present"})


def set_auto(path: str, *, enabled: bool) -> None:
    """Turning Auto on also turns generation on; turning it off returns to the manual setting."""
    if not enabled:
        write_values(path, {"auto": "false"})
        return
    values = read_profile(path)
    settings = {"auto": "true", "mode": "present"}
    if _whole(values, "target_fps") is None:
        settings["target_fps"] = str(FIRST_TARGET)
    write_values(path, settings)


def set_exact_fill(path: str, *, enabled: bool) -> None:
    """Turns exact fill on or off."""
    write_values(path, {"exact_fill": "true" if enabled else "false"})


def set_target(path: str, fps: int) -> None:
    """Sets the Auto target frame rate, clamped to its range."""
    low, high = TARGET_RANGE
    write_values(path, {"target_fps": str(min(max(int(fps), low), high))})


def set_real_limit(path: str, fps: int) -> None:
    """Sets the real frame rate limit, clamped to what the factor can fill."""
    ceiling = real_limit_ceiling(factor_of(read_profile(path)))
    write_values(path, {"real_fps_limit": str(min(max(int(fps), REAL_LIMIT_FLOOR), ceiling))})


def read_profile(path: str) -> dict[str, str]:
    """The keys and values of a profile file; empty when it does not exist."""
    values: dict[str, str] = {}
    if not Path(path).is_file():
        return values
    with Path(path).open(encoding="utf-8") as handle:
        for line in handle:
            content = line.split("#", 1)[0].strip()
            if "=" in content:
                key, value = content.split("=", 1)
                values[key.strip()] = value.strip().strip('"')
    return values


def _check_value(key: str, value: str) -> None:
    if key not in PROFILE_KEYS:
        msg = f"unsupported key {key}"
        raise ValueError(msg)
    allowed = PROFILE_KEYS[key]
    if allowed is not None and value not in allowed:
        msg = f"{key} must be one of {sorted(allowed)}"
        raise ValueError(msg)
    if allowed is None and not value.isdigit():
        msg = f"{key} must be a whole number"
        raise ValueError(msg)


def write_value(path: str, key: str, value: str) -> None:
    """Sets one key; see `write_values`."""
    write_values(path, {key: value})


def write_values(path: str, values: dict[str, str]) -> None:
    """Sets the keys, keeping every other line, and replaces the file once and atomically."""
    for key, value in values.items():
        _check_value(key, value)
    lines = []
    if Path(path).is_file():
        with Path(path).open(encoding="utf-8") as handle:
            lines = handle.read().splitlines()
    for key, value in values.items():
        replaced = False
        for index, line in enumerate(lines):
            if line.split("#", 1)[0].split("=", 1)[0].strip() == key and "=" in line:
                lines[index] = f"{key} = {value}"
                replaced = True
        if not replaced:
            lines.append(f"{key} = {value}")
    descriptor, temporary = tempfile.mkstemp(dir=Path(path).absolute().parent, prefix=".profile-")
    try:
        with os.fdopen(descriptor, "w", encoding="utf-8") as handle:
            handle.write("\n".join(lines) + "\n")
        if Path(path).is_file():
            shutil.copymode(path, temporary)
            status = Path(path).stat()
            with contextlib.suppress(PermissionError):
                os.chown(temporary, status.st_uid, status.st_gid)
        Path(temporary).replace(path)
    except BaseException:
        Path(temporary).unlink()
        raise
