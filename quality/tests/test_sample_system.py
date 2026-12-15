"""Unit tests for the Deck-side sampler's parsers on text copied from a Deck; loads the tool by path."""

import importlib.util
import sys
from pathlib import Path

SAMPLER_PATH = Path(__file__).resolve().parents[2] / "tools" / "deck" / "sample_system.py"
specification = importlib.util.spec_from_file_location("sample_system", SAMPLER_PATH)
assert specification is not None
assert specification.loader is not None
sample_system = importlib.util.module_from_spec(specification)
sys.modules["sample_system"] = sample_system
specification.loader.exec_module(sample_system)

PRESSURE = "some avg10=9.57 avg60=10.55 avg300=18.86 total=7264777546\nfull avg10=0.25 avg60=0.00 avg300=0.00 total=0\n"
DPM = "0: 200Mhz \n1: 1100Mhz *\n2: 1600Mhz \n"
DISKSTATS = (
    " 259 0 nvme0n1 4214699 373118 1093617902 1343332 549123 1003814 93655146 2436355 0 1504613 3870872 43067\n"
    " 259 1 nvme0n1p1 1 2 3 4 5 6 7 8 0 9 10\n"
)
THREAD_STAT = "4242 (deckfg-dump writer) S 1 2 3 4 5 6 7 8 9 10 111 22 0 0 20 0 1 0 5 100 200\n"


def test_pressure_reports_the_ten_second_average_of_each_kind():
    assert sample_system.parse_pressure("memory", PRESSURE) == {
        "pressure_memory_some_avg10": 9.57,
        "pressure_memory_full_avg10": 0.25,
    }


def test_meminfo_keeps_only_the_wanted_keys():
    text = "MemTotal: 100 kB\nMemAvailable: 40 kB\nDirty: 3 kB\nWriteback: 0 kB\nSwapFree: 7 kB\n"
    assert sample_system.parse_meminfo(text) == {
        "meminfo_MemAvailable_kb": 40.0,
        "meminfo_Dirty_kb": 3.0,
        "meminfo_Writeback_kb": 0.0,
        "meminfo_SwapFree_kb": 7.0,
    }


def test_cpu_jiffies_count_idle_and_iowait_as_idle():
    values = sample_system.parse_cpu_jiffies("cpu  10 20 30 40 50 60 70 0 0 0\ncpu0 1 1 1 1 1 1 1 0 0 0\n")
    assert values == {"cpu_total_jiffies": 280.0, "cpu_idle_jiffies": 90.0}


def test_the_active_clock_is_the_starred_line():
    assert sample_system.parse_active_megahertz(DPM) == 1100.0
    assert sample_system.parse_active_megahertz("0: 200Mhz \n") is None


def test_diskstats_picks_the_whole_device_not_a_partition():
    assert sample_system.parse_diskstats(DISKSTATS, "nvme0n1") == {
        "disk_sectors_written": 93655146.0,
        "disk_io_milliseconds": 1504613.0,
    }
    assert sample_system.parse_diskstats(DISKSTATS, "sda") == {}


def test_thread_ticks_add_user_and_system_time_and_keep_spaces_in_the_name():
    thread = sample_system.parse_thread_stat(4242, THREAD_STAT)
    assert thread == sample_system.ThreadTicks(thread_id=4242, name="deckfg-dump writer", ticks=133)


def test_a_truncated_thread_line_is_skipped():
    assert sample_system.parse_thread_stat(1, "1 (x) S 1 2") is None
    assert sample_system.parse_thread_stat(1, "garbage") is None
