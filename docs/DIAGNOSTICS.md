# Logs and frame recording

How to read what the layer writes and how to record frames on the Deck for analysis. Install and uninstall: [INSTALL.md](INSTALL.md). Keys: [SETTINGS.md](SETTINGS.md).

## Logs

Logs live in `~/.local/state/deck-framegen/logs/<pid>/`:

| File | Content |
|---|---|
| `layer.log` | events, warnings, `present stuck`, `generation-skipped` |
| `counters.log` | counters and timing windows |
| `fill-trace.bin` | 16 bytes per real frame; `tools/trace2csv.py` turns it into a table |
| `frame-clock.bin` | the time of every real frame, in any mode: a 32-byte header (wall clock and layer clock read together), then 8 bytes per frame (index, microseconds); a jump in the index marks lost frames. Written by a worker thread every 250 ms, with `telemetry = true` and `logging = full` |
| `images.log` | the first image of each distinct shape |
| dumps | frame files from a recording |

Limits:

- At game start the layer keeps the 10 newest directories, 50 MB of logs and 1 GB of dumps, and removes the rest.
- `logs/.no-prune` turns that off; `logs/prune-plan.txt` lists what would go; a directory holding a `.keep` file is never removed.
- A log file stops at 100 MB (`fill-trace.bin` at 8 MB). Writing stops below 5 GB free on the disk.
- `tools/deck/pack-logs.sh [--apply]` gzips `layer.log`, `counters.log` and `images.log` and packs the `frame-*.txt` files into `frames.tgz` for closed sessions except the newest and those with a `.keep` file. It is a dry run without `--apply` and refuses while the game runs. The recording files (`dump-*.raw`) are not touched. Read packed files with `zcat` or `tar xzf`.

The overlay shows `REAL` (frames the game presents) and `SHOWN` (frames the layer presents) over the last second, each with a `LOW` line: the rate of the slowest 1% of frames in the last ten seconds. It refreshes every 250 ms; `--` means no frames yet.

## Recording a burst

Needs RDR2 running with Deckito and a profile with `recorder = true` and `logging = full`.

```sh
tools/deck/record-burst.sh <name> [frames] [lead_seconds]
```

The script arms the recorder (`~/.config/deck-framegen/dump_burst`, `now:<frames>` or `<first_frame>:<frames>`), waits for `record-summary` in `layer.log`, and copies the files to `data/diag/<name>`. It checks every copied file by SHA-256 and removes the raw files on the Deck only when all match.

For sessions already on the Deck: `tools/deck/fetch-dumps.sh <pid> <name> [--delete]`.

Caps:

- The ring size: `DECKFG_RECORD_SLOTS`, default 24 slots of about 16 MB.
- The dump budget: `DUMP_BYTES_LIMIT`, 1 GB per game run. A burst that no longer fits is shortened or refused, and `layer.log` says so.

The summary reports frame time before and during the burst. The recorder is fine when p50 stays within 2% and p99 within 10%. The FPS strip is hidden during a burst.
