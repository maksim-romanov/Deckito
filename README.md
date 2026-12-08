# deck-framegen

A small, power-efficient frame interpolator for the Steam Deck OLED, built for one game first (Red Dead Redemption 2, native Vulkan).

Goal: fixed 2x frame generation (30 to 60, 45 to 90) that costs as little GPU time, memory bandwidth and power as possible on a 15 W shared APU.

Per-game profiles (TOML, hot-reloaded) are part of the design; only `rdr2` is planned for now.

Status: structure only. No algorithm is implemented yet.

| Path | Purpose |
|---|---|
| `reference/` | CPU reference in Python. The algorithm is designed and verified here first. |
| `shaders/` | GLSL compute shaders and their checked-in SPIR-V. |
| `crates/fg-gpu` | Vulkan compute passes (no game knowledge). |
| `crates/fg-bench` | Offline runner: per-pass GPU time, quality metrics, power. |
| `crates/fg-layer` | Implicit Vulkan layer for the game process (built last). |
| `docs/` | Architecture, budgets, decisions, roadmap, research notes (Russian). |

```sh
cargo build --workspace
cd reference && uv sync && uv run pytest
```

License: MIT.
