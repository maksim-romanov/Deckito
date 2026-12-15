"""Deck-side sampler: writes one JSON line of system counters per interval for a benchmark run.

Standard library only, so it runs on the Deck as it is. It reports cumulative counters and instantaneous gauges as read;
differences between lines are the analysis' job. It never touches the game or the layer.
"""

import argparse
import json
import time
from collections.abc import Mapping, Sequence
from dataclasses import asdict, dataclass
from pathlib import Path

GPU_ROOT = Path("/sys/class/drm")
GPU_DEVICE_PATTERN = "card*/device"
HWMON_PATTERN = "hwmon/hwmon*"
CPU_ROOT = Path("/sys/devices/system/cpu")
CPU_FREQUENCY_PATTERN = "cpu*/cpufreq/scaling_cur_freq"
PRESSURE_RESOURCES = ("cpu", "memory", "io")
MEMINFO_KEYS = ("MemAvailable", "SwapFree", "Dirty", "Writeback")
DISK_DEVICE = "nvme0n1"
GAME_PROCESS_NAME = "RDR2.exe"
BUSIEST_THREADS = 8
MICROS_PER_SECOND = 1_000_000
MILLIDEGREES_PER_DEGREE = 1000.0
KILOHERTZ_PER_MEGAHERTZ = 1000.0
DISKSTATS_SECTORS_WRITTEN = 9
DISKSTATS_IO_MILLISECONDS = 12
STAT_FIELDS_AFTER_NAME_BEFORE_TIMES = 11
ACTIVE_MARK = "*"


@dataclass(frozen=True, kw_only=True, slots=True)
class ThreadTicks:
    thread_id: int
    name: str
    ticks: int


@dataclass(frozen=True, kw_only=True, slots=True)
class SystemSample:
    wall_unix_micros: int
    monotonic_seconds: float
    values: Mapping[str, float]
    threads: Sequence[ThreadTicks]


def read_text(path: Path | str) -> str | None:
    try:
        return Path(path).read_text(encoding="utf-8", errors="replace")
    except OSError:
        return None


def parse_pressure(resource: str, text: str) -> dict[str, float]:
    values = {}
    for line in text.splitlines():
        kind, *fields = line.split()
        for field in fields:
            name, _, number = field.partition("=")
            if name == "avg10":
                values[f"pressure_{resource}_{kind}_avg10"] = float(number)
    return values


def parse_meminfo(text: str) -> dict[str, float]:
    wanted = {f"{key}:" for key in MEMINFO_KEYS}
    rows = (line.split() for line in text.splitlines())
    return {f"meminfo_{row[0].rstrip(':')}_kb": float(row[1]) for row in rows if row and row[0] in wanted}


def parse_cpu_jiffies(text: str) -> dict[str, float]:
    first = text.splitlines()[0].split()
    numbers = [float(field) for field in first[1:]]
    idle = numbers[3] + numbers[4]
    return {"cpu_total_jiffies": sum(numbers), "cpu_idle_jiffies": idle}


def parse_active_megahertz(text: str) -> float | None:
    for line in text.splitlines():
        if line.rstrip().endswith(ACTIVE_MARK):
            return float(line.split()[1].lower().removesuffix("mhz"))
    return None


def parse_diskstats(text: str, device: str) -> dict[str, float]:
    for line in text.splitlines():
        fields = line.split()
        if len(fields) > DISKSTATS_IO_MILLISECONDS and fields[2] == device:
            return {
                "disk_sectors_written": float(fields[DISKSTATS_SECTORS_WRITTEN]),
                "disk_io_milliseconds": float(fields[DISKSTATS_IO_MILLISECONDS]),
            }
    return {}


def parse_thread_stat(thread_id: int, text: str) -> ThreadTicks | None:
    open_index, close_index = text.find("("), text.rfind(")")
    if open_index < 0 or close_index < open_index:
        return None
    after_name = text[close_index + 2 :].split()
    if len(after_name) <= STAT_FIELDS_AFTER_NAME_BEFORE_TIMES + 1:
        return None
    user, system = after_name[STAT_FIELDS_AFTER_NAME_BEFORE_TIMES], after_name[STAT_FIELDS_AFTER_NAME_BEFORE_TIMES + 1]
    return ThreadTicks(thread_id=thread_id, name=text[open_index + 1 : close_index], ticks=int(user) + int(system))


def gpu_values() -> dict[str, float]:
    values: dict[str, float] = {}
    for device in GPU_ROOT.glob(GPU_DEVICE_PATTERN):
        busy = read_text(device / "gpu_busy_percent")
        if busy is None:
            continue
        values["gpu_busy_percent"] = float(busy)
        for clock in ("sclk", "mclk"):
            megahertz = parse_active_megahertz(read_text(device / f"pp_dpm_{clock}") or "")
            if megahertz is not None:
                values[f"gpu_{clock}_megahertz"] = megahertz
        for hwmon in device.glob(HWMON_PATTERN):
            temperature = read_text(hwmon / "temp1_input")
            power = read_text(hwmon / "power1_average")
            if temperature is not None:
                values["gpu_temperature_celsius"] = float(temperature) / MILLIDEGREES_PER_DEGREE
            if power is not None:
                values["gpu_power_average_watts"] = float(power) / MICROS_PER_SECOND
        break
    return values


def cpu_frequency_values() -> dict[str, float]:
    readings = (read_text(path) for path in CPU_ROOT.glob(CPU_FREQUENCY_PATTERN))
    kilohertz = [float(reading) for reading in readings if reading is not None]
    if not kilohertz:
        return {}
    return {
        "cpu_frequency_mean_megahertz": sum(kilohertz) / len(kilohertz) / KILOHERTZ_PER_MEGAHERTZ,
        "cpu_frequency_max_megahertz": max(kilohertz) / KILOHERTZ_PER_MEGAHERTZ,
    }


def game_process_id() -> int | None:
    for comm_path in Path("/proc").glob("[0-9]*/comm"):
        if (read_text(comm_path) or "").strip() == GAME_PROCESS_NAME:
            return int(comm_path.parent.name)
    return None


def busiest_threads(process_id: int | None) -> list[ThreadTicks]:
    if process_id is None:
        return []
    threads = []
    for stat_path in Path(f"/proc/{process_id}/task").glob("[0-9]*/stat"):
        text = read_text(stat_path)
        if text is not None and (thread := parse_thread_stat(int(stat_path.parent.name), text)) is not None:
            threads.append(thread)
    return sorted(threads, key=lambda thread: thread.ticks, reverse=True)[:BUSIEST_THREADS]


def take_sample() -> SystemSample:
    values: dict[str, float] = {}
    for resource in PRESSURE_RESOURCES:
        values |= parse_pressure(resource, read_text(f"/proc/pressure/{resource}") or "")
    values |= parse_meminfo(read_text("/proc/meminfo") or "")
    values |= parse_cpu_jiffies(read_text("/proc/stat") or "cpu 0 0 0 0 0")
    values |= parse_diskstats(read_text("/proc/diskstats") or "", DISK_DEVICE)
    values |= gpu_values()
    values |= cpu_frequency_values()
    return SystemSample(
        wall_unix_micros=time.time_ns() // 1000,
        monotonic_seconds=time.monotonic(),
        values=values,
        threads=busiest_threads(game_process_id()),
    )


def probe() -> None:
    sources = {
        "gpu device": list(GPU_ROOT.glob(GPU_DEVICE_PATTERN)),
        "cpu frequency": list(CPU_ROOT.glob(CPU_FREQUENCY_PATTERN))[:1],
        "pressure": [f"/proc/pressure/{resource}" for resource in PRESSURE_RESOURCES],
        "game process id": [str(game_process_id())],
    }
    for name, paths in sources.items():
        print(f"{name}: {paths or 'missing'}")
    print(json.dumps(asdict(take_sample()), indent=1))


def main() -> None:
    parser = argparse.ArgumentParser(description="Write one JSON line of system counters per interval")
    parser.add_argument("--output", type=Path, help="file to append to; required unless --probe")
    parser.add_argument("--interval", type=float, default=1.0, help="seconds between samples")
    parser.add_argument("--probe", action="store_true", help="print which sources exist and one sample, then exit")
    arguments = parser.parse_args()
    if arguments.probe:
        probe()
        return
    if arguments.output is None:
        parser.error("--output is required unless --probe")
    with arguments.output.open("a", encoding="utf-8") as output:
        while True:
            output.write(json.dumps(asdict(take_sample())) + "\n")
            output.flush()
            time.sleep(arguments.interval)


if __name__ == "__main__":
    main()
