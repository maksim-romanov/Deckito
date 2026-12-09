# deck-framegen

A small, power-efficient frame interpolator for the Steam Deck OLED, built for one game first (Red Dead Redemption 2, native Vulkan).

Goal: fixed 2x frame generation (30 to 60, 45 to 90) that costs as little GPU time, memory bandwidth and power as possible on a 15 W shared APU.

Per-game profiles (TOML, hot-reloaded) are part of the design; only `rdr2` is planned for now.

Status: working prototype. Dilate and interpolate passes, a Vulkan layer that presents generated frames in RDR2, and an offline bench and numpy mirror that check them.

| Path | Purpose |
|---|---|
| `reference/` | CPU reference in Python. The algorithm is designed and verified here first. |
| `crates/fg-gpu/shaders` | GLSL compute shaders and checked-in SPIR-V (`build.sh` regenerates). |
| `crates/fg-gpu` | Vulkan compute passes (no game knowledge). |
| `crates/fg-bench` | Offline runner: per-pass GPU time, quality metrics, power. |
| `crates/fg-layer` | Implicit Vulkan layer for the game process. |
| `docs/` | Architecture, budgets, decisions, roadmap, research notes (Russian). |

```sh
cargo build --workspace
cd reference && uv sync && uv run pytest
```

License: MIT.

## Deck tooling

`tools/deck/`: `inputd.py` (virtual keyboard fed through `/tmp/inputd.fifo`, run with `systemd-run --user`), `measure-flips.sh` (display flips/s per profile), `screenshot.sh`, `restart-game.sh`.
