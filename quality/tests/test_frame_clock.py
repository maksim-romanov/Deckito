"""Unit tests for the frame clock reader on synthetic files laid out like the layer's `frame-clock.bin`."""

import struct

import numpy as np
import pytest
from fgquality import frame_clock

WALL_MICROS = 1_797_000_000_000_000
OVERLAY_MICROS = 5_000_000
FRAME_GAP_MICROS = 33_000


def file_bytes(records, *, record_bytes=frame_clock.RECORD_BYTES, magic=frame_clock.MAGIC):
    header = magic + struct.pack("<II", record_bytes, 0) + struct.pack("<QI", WALL_MICROS, OVERLAY_MICROS) + bytes(4)
    return header + b"".join(struct.pack("<II", index, stamp) for index, stamp in records)


def steady_records(count, *, first_index=0, first_stamp=OVERLAY_MICROS):
    return [(first_index + i, (first_stamp + i * FRAME_GAP_MICROS) % frame_clock.STAMP_MODULUS) for i in range(count)]


def test_header_and_records_are_decoded():
    clock = frame_clock.parse_frame_clock(file_bytes(steady_records(4)))
    assert clock.wall_unix_micros == WALL_MICROS
    assert clock.overlay_micros == OVERLAY_MICROS
    assert clock.frame_indices.tolist() == [0, 1, 2, 3]


def test_a_partial_last_record_is_ignored():
    clock = frame_clock.parse_frame_clock(file_bytes(steady_records(3)) + b"\x01\x02\x03")
    assert len(clock.frame_indices) == 3


def test_a_wrong_magic_is_rejected():
    with pytest.raises(frame_clock.FrameClockError):
        frame_clock.parse_frame_clock(file_bytes(steady_records(2), magic=b"NOTCLOCK"))


def test_an_unknown_record_size_is_rejected():
    with pytest.raises(frame_clock.FrameClockError):
        frame_clock.parse_frame_clock(file_bytes(steady_records(2), record_bytes=12))


def test_a_file_shorter_than_the_header_is_rejected():
    with pytest.raises(frame_clock.FrameClockError):
        frame_clock.parse_frame_clock(b"FGCLOCK1")


def test_intervals_are_in_milliseconds_and_labelled_by_the_later_frame():
    series = frame_clock.intervals(frame_clock.parse_frame_clock(file_bytes(steady_records(4))))
    assert series.frames.tolist() == [1, 2, 3]
    assert np.allclose(series.milliseconds, FRAME_GAP_MICROS / 1000)


def test_a_jump_in_frame_index_drops_the_pair_across_it():
    records = [(0, 0), (1, 33_000), (5, 200_000), (6, 233_000)]
    series = frame_clock.intervals(frame_clock.parse_frame_clock(file_bytes(records)))
    assert series.frames.tolist() == [1, 6]


def test_the_32_bit_stamp_wrap_is_undone():
    near_wrap = frame_clock.STAMP_MODULUS - FRAME_GAP_MICROS
    records = steady_records(3, first_stamp=near_wrap)
    series = frame_clock.intervals(frame_clock.parse_frame_clock(file_bytes(records)))
    assert np.allclose(series.milliseconds, FRAME_GAP_MICROS / 1000)


def test_wall_time_follows_the_anchor_and_survives_the_wrap():
    near_wrap = frame_clock.STAMP_MODULUS - FRAME_GAP_MICROS
    clock = frame_clock.parse_frame_clock(file_bytes(steady_records(3, first_stamp=near_wrap)))
    wall = frame_clock.frame_wall_micros(clock)
    assert np.diff(wall).tolist() == [FRAME_GAP_MICROS, FRAME_GAP_MICROS]
    first_offset = (near_wrap - OVERLAY_MICROS) % frame_clock.STAMP_MODULUS
    assert wall[0] == WALL_MICROS + first_offset
