# deck-framegen

Experimental frame generation for the Steam Deck OLED, built as a Vulkan layer. It inserts one generated frame between two real frames (30 to 60, 45 to 90), using the motion vectors and depth the game itself renders, so silhouettes stay cleaner than with screen-space generators.

**Status: alpha. Red Dead Redemption 2 only, single-player only.**

> **Read this first**
> - Tested on one Deck OLED, SteamOS 3.9.5 to 3.9.8, RDR2 on the native Vulkan path (Proton), 1280x800. Other games, other resolutions and other hardware are not supported and untested.
> - The layer is loaded into the game process, the same way ReShade or MangoHud are. **Do not use it in online modes (RDR2 Online, GTA Online).** Rockstar may treat modified clients as cheating; there is no guarantee and no responsibility is taken for bans.
> - It can crash or hang the game, and a SteamOS update can break it. It is off unless you enable it for a game, and `./uninstall.sh` removes everything.
> - Not affiliated with Valve or Rockstar Games. Game and platform names belong to their owners.

## What you get (measured on one Deck, RDR2 city)

| | |
|---|---|
| Generation cost | about 1.7 ms GPU per generated frame |
| Real frames / shown frames | about 32 / about 64 per second |
| Generated frames that reached the display | 99.8% |
| Shown interval p50 / p95 / p99 | 14.4 / 18.8 / 23.6 ms (display 90 Hz) |

Latency is about one real frame higher than without it. It is not a replacement for a native 60 fps.

## Install

Needs SteamOS 3.x on a Steam Deck, `sudo` set up (`passwd`) only for the optional Decky plugin.

```sh
tar xzf deck-framegen-<version>.tar.gz && cd deck-framegen-<version>
./install.sh --with-plugin     # or ./install.sh for the layer only
```

Enable it for RDR2 with the "Add launch option" toggle in the Frame Gen Control plugin, or set the Steam launch option by hand:

```
DISABLE_GAMESCOPE_WSI=1 DECKFG_ENABLE=1 %command%
```

(`DISABLE_GAMESCOPE_WSI=1` is required, otherwise generated frames are lost. `PROTON_NO_NTSYNC=1` in front of them is a separate Proton tweak that was faster for RDR2 on the test Deck; it is optional.) Start the game after changing it. With `overlay = true` in the profile the real and shown fps are drawn on screen; generated frames carry a small red marker while `generated_marker = true`.

Per-game settings live in `~/.config/deck-framegen/profiles/<executable>.toml` (hot-reloaded). See `deploy/rdr2.toml`.

## Uninstall

```sh
./uninstall.sh            # layer, manifest, plugin
./uninstall.sh --purge    # also profiles and logs
```

Then remove `DISABLE_GAMESCOPE_WSI=1 DECKFG_ENABLE=1` from the game's launch options. `DECKFG_DISABLE=1` switches the layer off for one run.

## Something wrong?

`./collect-logs.sh` writes `~/deck-framegen-report.tar.gz` (latest game log, profile, SteamOS, Mesa and gamescope versions). Check it for anything private before attaching it to an issue. Logs are in `~/.local/state/deck-framegen/logs/<pid>/layer.log` (only `*.log` files are collected); a line starting with `profile error` means the profile was rejected and generation is off.

## Known limits

- Finds the game's velocity, depth and HUD-less colour buffers with a heuristic tuned on RDR2's render graph.
- Frame size must be below 2^20 pixels (1280x800 fits, 1080p does not).
- Fixed 2x; a 3x mode is planned.
- Needs gamescope's own WSI layer disabled, so VRR and HDR through gamescope are not available to the game.
- Quality: thin objects at large motion and camera turns still show artifacts.

## Development

| Path | Purpose |
|---|---|
| `crates/fg-gpu` | Vulkan compute passes (scatter, resolve, interpolate) and the GLSL shaders with checked-in SPIR-V (`shaders/build.sh` regenerates). |
| `crates/fg-layer` | The implicit Vulkan layer: hooks, role detection, pacing, presenter. |
| `crates/fg-bench` | Offline runner for recorded frames: GPU time per pass, output dump. |
| `reference/` | Python reference and the quality harness. |
| `decky-plugin/` | Decky Loader plugin (Python backend, React frontend). |
| `deploy/`, `scripts/` | Layer manifest, install, uninstall, log collection, release build. |
| `docs/` | Architecture, decisions, measurements. Russian development notes. |

```sh
cargo test --workspace
scripts/build-release.sh      # needs cargo-zigbuild, zig, pnpm, zip
cd decky-plugin && pnpm install && pnpm build && python -m pytest tests
```

License: MIT. Third-party components: see `THIRD_PARTY.md`.
