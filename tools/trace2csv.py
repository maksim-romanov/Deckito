#!/usr/bin/env python3
"""Turns a fill-trace.bin from the layer into CSV on stdout.

usage: trace2csv.py fill-trace.bin > fill-trace.csv
Columns: arrival_us, delay_us, filling, replaced, generated, dropped_early, acquired,
t1, t2, t3, t4, limiter_us, acquire_wait_us, generate_us. `acquired` < `generated` is a frame that lost
generated frames for want of a free swapchain image.
"""

import struct
import sys
from collections.abc import Iterator
from pathlib import Path

RECORD = 16
MAGIC = b"FGTRACE3"
EXPECTED_ARGUMENT_COUNT = 2


def rows(
    data: bytes,
) -> Iterator[tuple[int, int, int, int, int, int, int, float, float, float, float, int, int, int]]:
    """Yields one tuple per FGTRACE3 record (arrival, delay and times in microseconds, flags, stage fractions 0 to 1).

    Raises SystemExit if the file is not FGTRACE3.
    """
    if data[:8] != MAGIC or struct.unpack_from("<I", data, 8)[0] != RECORD:
        msg = "not a FGTRACE3 file"
        raise SystemExit(msg)
    for offset in range(16, len(data) - RECORD + 1, RECORD):
        arrival, delay, flags, t1, t2, t3, t4, limiter, acquire, generate = struct.unpack_from(
            "<IHB4BBHH", data, offset
        )
        yield (
            arrival,
            delay * 10,
            flags & 1,
            flags >> 1 & 1,
            flags >> 2 & 7,
            flags >> 5 & 3,
            acquire >> 13,
            round(t1 / 255, 3),
            round(t2 / 255, 3),
            round(t3 / 255, 3),
            round(t4 / 255, 3),
            limiter * 100,
            (acquire & 0x1FFF) * 10,
            generate * 10,
        )


def main() -> None:
    if len(sys.argv) != EXPECTED_ARGUMENT_COUNT:
        raise SystemExit(__doc__)
    with Path(sys.argv[1]).open("rb") as handle:
        data = handle.read()
    print(
        "arrival_us,delay_us,filling,replaced,generated,dropped_early,acquired,t1,t2,t3,t4,limiter_us,acquire_wait_us,generate_us"
    )
    for row in rows(data):
        print(",".join(str(value) for value in row))


if __name__ == "__main__":
    main()
