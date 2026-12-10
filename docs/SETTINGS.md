# Settings

Per game, in `~/.config/deck-framegen/profiles/<executable>.toml` (lowercase name without the extension, so `RDR2.exe` uses `rdr2.toml`), reloaded while the game runs. `DECKFG_PROFILE=<path>` picks a file explicitly. A process without a profile file runs with the layer off. A working example is `deploy/rdr2.toml` (overlay and marker on).

A profile holds settings only. It does not tell the layer where the game's depth and velocity buffers are; that search is built in and tuned on RDR2 (see [ARCHITECTURE.md](ARCHITECTURE.md#data-from-the-game)).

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
| `consistency_low`, `consistency_high`, `occlusion_low`, `occlusion_high`, `hud_threshold` | generator thresholds, tuned on RDR2 (defaults 0.03, 0.12, 0.10, 0.30, 0.05); change them only with the debug layers open |

The Decky plugin has an Auto switch with a target FPS slider and a manual Off, 2x, 3x slider; a setting that needs more images than the game started with applies after a restart. `real_fps_limit` wins over the Steam limit; without it the limit is read from gamescope with `xprop`.
