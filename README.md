# Deckito

Frame generation for the Steam Deck OLED, built as a Vulkan layer for **Red Dead Redemption 2 at native 1280x800 and 90 Hz**.

The goal is simple: play at the screen's native resolution and refresh rate without blur. Upscalers and screen-space generators (MAKO and others) smeared the picture too much to play. Deckito does not touch the resolution. It fills the gaps between real frames using the velocity and depth buffers the game already renders, so edges stay sharper than with generators that only see the picture.

30 real fps become 90 shown (×3), or 45 become 90 (×2). Alpha, single-player only.

> **Before you try it**
> - Tested on one Deck OLED, SteamOS 3.9, RDR2 on the native Vulkan path, 1280x800. Nothing else is supported.
> - The layer is loaded into the game process. **Do not enable it for games with anti-cheat or online modes (including RDR2 Online).** The publisher may treat it as cheating.
> - It can crash or freeze the game, and a SteamOS update can break it. It is off until you enable it per game.
> - Not affiliated with Valve or Rockstar Games.

## How it works

1. The layer copies the game's velocity, depth and HUD-less colour before the HUD is drawn.
2. Three compute passes build each generated frame: scatter (move every pixel along its velocity), resolve (pick the nearest surface), interpolate (fill holes, sample both real frames, restore the HUD).
3. A presenter thread shows the generated and real frames at even intervals on the 90 Hz display.

Details: `docs/ARCHITECTURE.md`.

## Numbers

Measured in the RDR2 city, 90 Hz, ×3.

| | |
|---|---|
| Generation cost | ~3.7 ms GPU for two frames |
| Shown interval | p50 11.1 ms, p95 12–14 ms |
| Frames lost | 1–2% |
| Added latency | about one real frame |

## Install

```sh
tar xzf deckito-<version>.tar.gz && cd deckito-<version>
./install.sh --with-plugin      # or ./install.sh for the layer only
```

The installer checks the files against `SHA256SUMS` before using sudo and refuses to run while a game with a profile is open.

Set the game's Steam launch option (the plugin has a toggle for it):

```
DISABLE_GAMESCOPE_WSI=1 DECKFG_ENABLE=1 %command%
```

`DISABLE_GAMESCOPE_WSI=1` is required, otherwise generated frames are lost. Keep the Steam frame limit at 90.

## Settings

Per game, in `~/.config/deck-framegen/profiles/<executable>.toml`, reloaded while the game runs. A working example is `deploy/rdr2.toml`.

| Key | Meaning |
|---|---|
| `mode` | `present` shows generated frames, `off` leaves the game untouched |
| `generated_frames` | 1 for ×2, 2 for ×3 (manual mode) |
| `auto` | `true` reaches `target_fps` with as little generation as possible: none when the game already delivers it, otherwise 2x or 3x |
| `target_fps` | 30 to 90, default 90; 90, 45 and 30 divide a 90 Hz screen evenly |
| `exact_fill` | with `auto`: add exactly the missing frames instead of stepping between 2x and 3x (experimental) |
| `min_present_gap_micros` | least time between two presents (default 11100, the 90 Hz period) |
| `real_fps_limit` | cap on real frames per second (30 for ×3 at 90 Hz) |
| `hold_circle = x, y, radius` | show the real frame inside a circle, e.g. the minimap (up to 4) |
| `vignette` | show the nearer real frame in the screen corners (0 = off) |
| `overlay` | draw real and shown fps |
| `generated_marker` | draw a red circle on generated frames (default true) |
| `force_fifo` | force the FIFO present mode (default true) |
| `acquire_wait_micros` | how long to wait for a spare swapchain image (default 12000) |

The plugin has an Auto switch with a target FPS slider and a manual Off, 2x, 3x slider; a setting that needs more images than the game started with applies after a restart. `real_fps_limit` wins over the Steam limit; without it the limit is read from gamescope with `xprop`. `deploy/rdr2.toml` turns the overlay and the marker on.

## Uninstall and logs

```sh
./uninstall.sh [--purge]
./collect-logs.sh        # writes ~/deckito-report.tar.gz (home path and user name redacted), check it before sharing
```

`DECKFG_DISABLE=1` switches the layer off for one run. Logs are in `~/.local/state/deck-framegen/logs/<pid>/layer.log`.

## Known limits

- Finds the game's buffers with a heuristic tuned on RDR2.
- Frame size must stay under 2^20 pixels (1280x800 fits, 1080p does not).
- Needs gamescope's own WSI layer off, so VRR and HDR through gamescope are unavailable.
- Thin objects in fast motion and hard camera turns still show halos.
- RDR2 itself is CPU-bound in forests and cities: when real fps drops, shown fps drops with it. Play on the charger.

## Development

```sh
cargo test --workspace
scripts/lint.sh               # rustfmt, clippy, ruff, Biome; --fix rewrites the files
quality/gate.sh                # the generator's output must match the golden hash
scripts/build-release.sh       # needs cargo-zigbuild, zig, pnpm, zip
```

`crates/fg-gpu` compute shaders (rebuild SPIR-V with `glslangValidator -V`), `crates/fg-layer` the Vulkan layer, `crates/fg-bench` offline runner, `quality/` benchmarks, `decky-plugin/` the Decky plugin, `docs/` notes, `site/` the landing page (Astro).

### Landing page

```sh
cd site && pnpm install && pnpm dev     # http://localhost:4321/Deckito/
pnpm test && pnpm check && pnpm build && pnpm budget

# a scene = a folder in site/src/scenes/<name>/, built from recorded dumps (never published)
python3 scripts/make-scene.py --dumps data/diag/163060 --first 210040 --count 31 --name run --order 1 --title "On foot"
python3 scripts/make-scene.py --thumbs-only --name run    # only (re)build the timeline thumbnails
```

Add or delete a scene folder and rebuild; the page lists whatever is there. Pushes to `main` that touch `site/` deploy to GitHub Pages.

MIT. Third-party components: `THIRD_PARTY.md`.
