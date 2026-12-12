# Architecture

Deckito LFG (Low-end Frame Generation).

Goal: RDR2 on the Steam Deck OLED at native 1280x800 and 90 Hz, without losing sharpness. That is why there is no upscaler and no generator that sees only the picture: the layer takes the game's own velocity and depth.

## Data from the game

The layer finds three 1280x800 frame buffers by format, size and pass order (`roles`):

| Buffer | Format | Purpose |
|---|---|---|
| Velocity | `R16G16_SFLOAT` | pixels, current frame to previous (`prev(x) = cur(x + v)`) |
| Depth | `D32_SFLOAT_S8_UINT` | reverse-Z |
| Colour without HUD | `B10G11R11_UFLOAT` | what the game draws before the HUD |

The search is fixed in `crates/fg-layer/src/roles.rs` and tuned on RDR2 on its native Vulkan path. A profile does not change it. A game with other formats, another velocity encoding or a DX12 path through VKD3D-Proton needs changes to that search before a profile can work for it.

The copies live in a ring of slots; two adjacent real frames are needed. The HUD comes from the presented frame (the swapchain): where it differs from the HUD-less colour by more than the `hud_threshold`, the pixel is taken from the real frame.

## Generation (`crates/fg-gpu`)

For every moment `t` between the frames (1/3 and 2/3 at ×3) there are three passes:

1. **scatter**: every pixel of the current frame moves along its velocity to its position at time `t`; the nearest one by depth wins (`atomicMax`, key: 12 bits of log depth and the pixel number, so a frame can have at most 2^20 pixels).
2. **resolve**: decodes the winners into flow, depth and a "has a surface" flag, and drops background leaks.
3. **interpolate**:
   - holes: a thin crack takes the flow of its neighbour, a wide one (uncovered background) takes the flow of the farthest surface found by eight rays;
   - samples from the previous and the current frame along the flow; a sample whose depth does not match the found surface is not used for this pixel (it is hidden behind another object); in holes the frame whose sample point lies on the farther surface is used;
   - fall back to the nearest real frame when colour and depth disagree, fade out near screen borders;
   - the HUD comes from the real frame, and `hold_circle` areas show the real frame as is.

## Layer (`crates/fg-layer`)

- The `vkQueuePresentKHR` hook copies the three buffers, starts generation and hands control back to the game. The swapchain gets spare images (`3N+4`, 13 at ×3).
- Spare swapchain images for generated frames are taken ahead of time by the `deckfg-spares` thread (`spare_pool.rs`, polls with `try_lock` on the queue lock, keeps 3 ready); the present hook only collects what is ready and never waits, so a frame that finds fewer images goes out with fewer generated frames. `vkCmdDraw*`, `vkCmdDispatch*` and `vkCmdBeginRendering*` are hooked only when a capture is requested before the game starts (`DECKFG_FRAMES`, `dump_frames`).
- `real_fps_limit` keeps the game at a set real frame rate (30 at ×3 on 90 Hz). Reading the Steam limit through `xprop` is not verified on the Deck, so set the limit explicitly. With `auto = true` the layer takes `target_fps` and picks the mode itself: no generation, ×2 (limit target/2) or ×3 (target/3); with `exact_fill = true` the game runs at its own speed up to the target and the missing frames are scheduled on the display grid (`fill.rs`). With `fill_even = true` (`even.rs`) the grid carries an even timeline instead: each slot shows its own moment, and a real frame that misses a slot is replaced by an interpolated one blitted into the game's own swapchain image after the interpolation has read it.
- The presenter thread executes presents on a schedule. `pacing` builds the schedule: the interval between real frames is smoothed, and generated frames are placed at fractions of the interval. Two presents are never closer than `min_present_gap_micros` (default 11100 µs, the 90 Hz period). Before, the first frame left late by the generation time and the second right behind it, so every triple had a 22 ms interval.
- Without `DECKFG_ENABLE=1` the layer is inactive. A game profile is a TOML file in `~/.config/deck-framegen/profiles/`, reloaded every 60 frames.
- A watchdog writes "present stuck" to `layer.log` when a present does not return for over a second.
- Frame recording for analysis is a burst of consecutive frames (`dump_burst`, `tools/deck/record-burst.sh`): the copy stage writes the inputs into a preallocated ring of cached host memory in the same command buffer, a `SCHED_IDLE` thread writes the files. The game never waits for it: with no free slot the frame is skipped and listed in `dump-gaps.txt`. `dump_frames` stays for one-off exploration of unknown games and does slow the game.
- Do not run it together with MAKO, lsfg-vk or OptiScaler FG.

## Packages

| Package | Purpose |
|---|---|
| `fg-gpu` | passes, resources, GLSL (SPIR-V is committed) |
| `fg-core` | logic that makes no Vulkan calls: profile, pacing, fill planning, timing; each module is tested alone |
| `fg-layer` | the layer for the game process, `cdylib`, `panic = unwind` (hooks catch panics and return the game to normal presenting) |
| `fg-bench` | runs recorded frames, measurements, image output |
| `quality/` | quality benchmarks and the golden hash (`gate.sh`) |
| `decky-plugin/` | control panel in Decky Loader |

Generation runs on two lanes (`generate.rs`): each owns its command buffers, fences, outputs and `FrameGen`. A frame uses the next idle lane; the game thread never waits for GPU work of an earlier frame, and with both lanes busy the frame goes out without generated frames (`generation-skipped` in `layer.log`). The store copy starts with an `ALL_COMMANDS` barrier, so overwriting a slot waits on the GPU for generation that still reads it.
