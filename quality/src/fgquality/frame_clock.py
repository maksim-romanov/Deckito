"""Reads `frame-clock.bin`, the real-frame time series the layer writes while telemetry is on.

It does not align the series with other logs; `record_impact` does that by frame index.
"""

import struct
from dataclasses import dataclass
from pathlib import Path

import numpy as np
from numpy.typing import NDArray

MAGIC = b"FGCLOCK1"
HEADER_BYTES = 32
RECORD_BYTES = 8
STAMP_MODULUS = 1 << 32
MICROS_PER_MILLI = 1000.0


class FrameClockError(ValueError):
    """The file is not a frame clock this reader understands."""


@dataclass(frozen=True, kw_only=True, slots=True)
class FrameClock:
    wall_unix_micros: int
    overlay_micros: int
    frame_indices: NDArray[np.uint32]
    stamps_micros: NDArray[np.uint32]


@dataclass(frozen=True, kw_only=True, slots=True)
class Intervals:
    """Gaps between consecutive real frames; `frames[i]` is the later frame of the pair `milliseconds[i]` spans."""

    frames: NDArray[np.int64]
    milliseconds: NDArray[np.float64]


def parse_frame_clock(data: bytes) -> FrameClock:
    """Decodes the file contents; a partial last record is ignored."""
    if len(data) < HEADER_BYTES or data[: len(MAGIC)] != MAGIC:
        message = "missing frame clock header"
        raise FrameClockError(message)
    (record_bytes,) = struct.unpack_from("<I", data, 8)
    if record_bytes != RECORD_BYTES:
        message = f"unsupported record size {record_bytes}"
        raise FrameClockError(message)
    wall_unix_micros, overlay_micros = struct.unpack_from("<QI", data, 16)
    record_count = (len(data) - HEADER_BYTES) // RECORD_BYTES
    records = np.frombuffer(data, dtype="<u4", count=record_count * 2, offset=HEADER_BYTES).reshape(-1, 2)
    return FrameClock(
        wall_unix_micros=wall_unix_micros,
        overlay_micros=overlay_micros,
        frame_indices=records[:, 0].astype(np.uint32),
        stamps_micros=records[:, 1].astype(np.uint32),
    )


def read_frame_clock(path: Path) -> FrameClock:
    return parse_frame_clock(path.read_bytes())


def intervals(clock: FrameClock) -> Intervals:
    """Gaps between consecutive frames; pairs across a lost-frame jump are dropped, the 32-bit wrap is undone."""
    indices = clock.frame_indices.astype(np.int64)
    stamps = clock.stamps_micros.astype(np.int64)
    consecutive = np.diff(indices) == 1
    gaps_micros = np.diff(stamps) % STAMP_MODULUS
    return Intervals(
        frames=indices[1:][consecutive],
        milliseconds=gaps_micros[consecutive] / MICROS_PER_MILLI,
    )


def frame_wall_micros(clock: FrameClock) -> NDArray[np.int64]:
    """Wall-clock time of every frame in Unix microseconds, from the anchor in the header."""
    stamps = clock.stamps_micros.astype(np.int64)
    first_offset = (stamps[0] - clock.overlay_micros) % STAMP_MODULUS
    steps = np.diff(stamps) % STAMP_MODULUS
    offsets = first_offset + np.concatenate(([0], np.cumsum(steps)))
    return clock.wall_unix_micros + offsets
