# Settings

Per game, in `~/.config/deck-framegen/profiles/<executable>.toml` (lowercase name without the extension, so `RDR2.exe` uses `rdr2.toml`), reloaded while the game runs. `DECKFG_PROFILE=<path>` picks a file explicitly. A process without a profile file runs with the layer off. A working example is `deploy/rdr2.toml` (overlay and marker on).

A profile with an unknown key, an unknown `mode` or `logging` value, a boolean other than `true` or `false`, or a non-finite number is rejected: the layer stays off and the error is logged once. `#` comments (also after a value) and a leading byte order mark are ignored. An empty profile uses every default below.

A profile holds settings only. It does not tell the layer where the game's depth and velocity buffers are; that search is built in and tuned on RDR2 (see [ARCHITECTURE.md](ARCHITECTURE.md#data-from-the-game)).

| Key | Meaning |
|---|---|
| `mode` | `present` shows generated frames, `off` leaves the game untouched |
| `generated_frames` | 1 for ×2, 2 for ×3, 3 for ×4, 4 for ×5 (manual mode, 1 to 4; with `auto`, `exact_fill` and `fill_cap` or `fill_even` the most frames added in one gap, at least 3) |
| `auto` | `true` reaches `target_fps` with as little generation as possible: none when the game already delivers it, otherwise 2x or 3x |
| `target_fps` | 30 to 90, default 90; 90, 45 and 30 divide a 90 Hz screen evenly |
| `exact_fill` | with `auto`: add exactly the missing frames instead of stepping between 2x and 3x (experimental) |
| `fill_cap` | with `exact_fill`: hold the game at this many real frames per second (up to `target_fps`, e.g. 30; a value below the least rate that `generated_frames` can fill is raised to it, 23 at `target_fps` 90 and 3 generated frames) while the grid stays at `target_fps`; dips below the cap get up to 3 generated frames. Needs a game restart to get the ×4 swapchain; 0 (default) holds the game at `target_fps` |
| `fill_even` | with `exact_fill`: every display slot shows its own moment of motion; a real frame that misses a slot is replaced by an interpolated one, so the screen holds 90 Hz through dips at about 28 ms of delay (experimental, needs a game restart for the swapchain) |
| `telemetry` | default `false`: timing windows, fill traces and their log lines, the time of every real frame in `frame-clock.bin`, plus a `telemetry:` line with the bookkeeping's own cost per real frame; needs `logging = full` to reach the disk |
| `logging` | `off` writes nothing under the log directory, `basic` (default) only `layer.log` and `counters.log`, `full` also `images.log`, `frame-*.txt` dumps and `fill-trace.bin` |
| `recorder` | default `false`: lets the `dump_burst` trigger file start a frame recording (`tools/deck/record-burst.sh`) |
| `min_present_gap_micros` | least time between two presents, up to 50000 (default 11100, the 90 Hz period) |
| `shortest_interval_ms`, `longest_interval_ms` | real-frame intervals outside this range (default 8 and 100) are not used to pace generated frames |
| `real_fps_limit` | cap on real frames per second, up to 240 (30 for ×3 at 90 Hz) |
| `vignette` | show the nearer real frame in the screen corners (0 = off) |
| `learned_blend` | path of a trained blend weights file (`training/README.md`); empty or unset = off. Read when the generator is created, so a change applies after a restart; a missing or unusable file is logged in `layer.log` and the hand-tuned blend runs |
| `overlay` | draw real and shown fps |
| `generated_marker` | draw a red circle on generated frames (default false) |
| `force_fifo` | force the FIFO present mode (default true) |
| `consistency_low`, `consistency_high`, `occlusion_low`, `occlusion_high`, `hud_tolerance` | generator thresholds, tuned on RDR2 (defaults 0.03, 0.12, 0.10, 0.30, 0.03); `hud_tolerance` is the difference between the presented frame and the colour without HUD that counts as the game's post-processing, not as HUD (at least 0); change them only with the debug layers open |

The Decky plugin has an Auto switch with a target FPS slider and a manual Off, 2x, 3x slider; a setting that needs more images than the game started with applies after a restart. `real_fps_limit` wins over the Steam limit; without it the limit is read from gamescope with `xprop`.

## Other switches

| Where | Name | Effect |
|---|---|---|
| Launch options | `DECKFG_ENABLE=1` | loads the layer; without it the layer is not in the game process |
| Launch options | `DECKFG_DISABLE=1` | skips the layer for one run |
| Environment | `DECKFG_PROFILE=<path>` | profile file to use |
| Environment | `DECKFG_OUT`, `DECKFG_FRAMES`, `DECKFG_DUMP_FRAMES`, `DECKFG_RECORD_SLOTS` | output directory, report interval, one-off pixel dumps, recorder ring size (development) |
| File `~/.config/deck-framegen/dump_frames` | frame numbers | same as `DECKFG_DUMP_FRAMES` |
| File `~/.config/deck-framegen/dump_burst` | `now:<n>` or `<frame>:<n>` | starts a recording burst when the profile has `recorder = true` |
| File `logs/.no-prune` | | turns the removal of old sessions off |
| File `logs/<pid>/.keep` | | keeps one session from removal |

Development profile: `logging = full`, `telemetry = true`, `recorder = true`, `generated_marker = true`.
