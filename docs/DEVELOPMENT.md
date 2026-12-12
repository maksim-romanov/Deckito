# Development

```sh
cargo test --workspace
scripts/lint.sh               # rustfmt, clippy, ruff, Biome; --fix rewrites the files
quality/gate.sh                # the generator's output must match the golden hash
scripts/build-release.sh       # needs cargo-zigbuild, zig, pnpm, zip
```

Recording frames on the Deck (RDR2 running with Deckito, profile with `recorder = true`, `logging = full`): `tools/deck/record-burst.sh <name> [frames]` arms the burst recorder (`~/.config/deck-framegen/dump_burst`, `now:<frames>` or `<first_frame>:<frames>`), waits for `record-summary` in `layer.log` and copies the files to `data/diag/<name>`. The burst is capped by the ring size (`DECKFG_RECORD_SLOTS`, default 24 slots of about 16 MB). It is also capped by the dump budget (`DUMP_BYTES_LIMIT`, 1 GB per game run): a burst that no longer fits is shortened or refused, and `layer.log` says so. `record-burst.sh` checks every copied file by SHA-256 and removes the raw files on the Deck only when all match; `tools/deck/fetch-dumps.sh <pid> <name> [--delete]` does the same for sessions already on the Deck. The summary reports frame time before and during the burst; the recorder is fine when p50 stays within 2% and p99 within 10%. The FPS strip is hidden during a burst.

Logs live in `~/.local/state/deck-framegen/logs/<pid>/` (`layer.log`, `counters.log`, `fill-trace.bin`, a 16-byte record per real frame that `tools/trace2csv.py` turns into a table, dumps). At game start the layer keeps the 10 newest directories, 50 MB of logs and 1 GB of dumps, and removes the rest (`logs/.no-prune` turns that off; `logs/prune-plan.txt` lists what would go). A directory holding a `.keep` file is never removed. `images.log` lists only the first image of each distinct shape. `tools/deck/pack-logs.sh [--apply]` gzips the text logs and frame dumps of closed sessions except the newest (dry run without `--apply`; refuses while the game runs; read them with `zcat`/`tar xzf`). Writing stops below 5 GB free on the disk; a log file stops at 100 MB (`fill-trace.bin` at 8 MB).

Shaders live in `crates/fg-gpu/shaders`; rebuild SPIR-V with `glslangValidator -V`. The CPU reference is checked with `uv sync && uv run pytest`. Benchmarks: [quality/README.md](../quality/README.md).

## Release

Set the new version in `Cargo.toml`, merge, then push a matching tag:

```sh
git tag v<version> && git push origin v<version>
```

The `release` workflow builds the archive, the Decky plugin zip and `install.sh` (from `scripts/get-deckito.sh`), attests them and publishes a GitHub Release. It fails when the tag and the crate version differ. Pushes to `main` that touch the build run the same build without publishing.

## Landing page

```sh
cd site && pnpm install && pnpm dev     # http://localhost:4321/Deckito-LFG/
pnpm lint && pnpm check && pnpm test && pnpm build && pnpm verify && pnpm budget
```

A scene is a folder in `site/src/scenes/<name>/`, built from recorded dumps (never published):

```sh
uv run python scripts/make_scene.py --dumps data/diag/163060 --first 210040 --count 31 --name run --order 1 --title "On foot"
uv run python scripts/make_scene.py --thumbs-only --name run    # only (re)build the timeline thumbnails
```

Add or delete a scene folder and rebuild; the page lists whatever is there. Pushes to `main` that touch `site/` deploy to GitHub Pages (`.github/workflows/pages.yml`).

## README animation

```sh
uv run python scripts/make_readme_animation.py      # docs/media/pipeline.webp, from the layers of the "run" scene
```

Needs numpy and Pillow with AVIF and WebP support. Re-render it only when the pipeline changes: every new version adds about 4 MB to the history.

## Deck tools

`tools/deck/` has helper scripts that run against a Deck over `ssh deck` (screenshots, input, flip and rate measurements, game restart).

The overlay shows `REAL` (frames the game presents) and `SHOWN` (frames the layer presents) over the last second, each with a `LOW` line: the rate of the slowest 1% of frames in the last ten seconds. It refreshes every 250 ms; `--` means no frames yet.
