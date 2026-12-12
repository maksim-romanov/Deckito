"""Summaries of the layer log: measured rates, layer health and the stepped auto level.

Reads only the end of the log; does not locate sessions.
"""

import os
import re
from pathlib import Path


def diagnostics_directory(home: str) -> str:
    """The directory holding one log folder per game process."""
    return str(Path(home) / ".local" / "state" / "deck-framegen" / "logs")


def _last_p50(text: str, name: str) -> int | None:
    found = re.findall(rf"{name} us: n=\d+ p50=(\d+)", text)
    return int(found[-1]) if found else None


def _tail(log: str, size: int = 20000) -> str:
    with Path(log).open("rb") as handle:
        handle.seek(0, os.SEEK_END)
        handle.seek(max(0, handle.tell() - size))
        return handle.read().decode("utf-8", errors="replace")


def live_rates(log: str) -> dict[str, float | None]:
    """Real and shown frames per second, from the newest interval medians in the log."""
    text = _tail(log)
    rates: dict[str, float | None] = {}
    for key, name in (("real_fps", "real interval"), ("shown_fps", "shown interval")):
        micros = _last_p50(text, name)
        rates[key] = round(1_000_000 / micros, 1) if micros is not None and micros != 0 else None
    return rates


# Process-lifetime cache so each poll reads only the log bytes appended since the last one.
_LOG_SCAN: dict[str, tuple[int, int | None, int | None]] = {}


def _scan_log(log: str) -> tuple[int | None, int | None]:
    """Reads the log from where the last call stopped: (swapchain generated frames, auto level)."""
    offset, generated, level = _LOG_SCAN.get(log, (0, None, None))
    if Path(log).stat().st_size < offset:
        offset, generated, level = 0, None, None
    with Path(log).open("rb") as handle:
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
        "hook_ms": round(hook_micros / 1000, 1) if hook_micros is not None and hook_micros != 0 else None,
        "lost_percent": lost,
        "started_factor": started_factor(log),
        "auto_level": auto_level(log),
    }
