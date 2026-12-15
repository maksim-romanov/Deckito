# Architecture

How Deckito LFG (Low-end Frame Generation) works. Why it is built this way: [decisions](decisions/README.md). Terms: [GLOSSARY.md](GLOSSARY.md). Settings: [SETTINGS.md](SETTINGS.md).

Goal: RDR2 on the Steam Deck OLED at native 1280x800 and 90 Hz, without losing sharpness. There is no upscaler and no generator that sees only the picture: the layer takes the game's own velocity and depth.

```mermaid
flowchart LR
    game[Game] -->|vkQueuePresentKHR| hook[Present hook]
    hook --> copy[Copy velocity, depth, HUD-less colour]
    copy --> gen[fg-gpu: scatter, resolve, interpolate]
    gen --> plan[pacing: schedule]
    plan --> presenter[Presenter thread]
    presenter --> display[Swapchain]
```

## Data from the game

The layer finds three 1280x800 frame buffers by format, size and pass order (`roles`):

| Buffer | Format | Purpose |
|---|---|---|
| Velocity | `R16G16_SFLOAT` | pixels, current frame to previous (`prev(x) = cur(x + v)`) |
| Depth | `D32_SFLOAT_S8_UINT` | reverse-Z |
| Colour without HUD | `B10G11R11_UFLOAT` | what the game draws before the HUD |

The search is fixed in `crates/fg-layer/src/roles.rs` and tuned on RDR2 on its native Vulkan path. A profile does not change it. A game with other formats, another velocity encoding or a DX12 path through VKD3D-Proton needs changes to that search before a profile can work for it.

The copies live in a ring of slots; two adjacent real frames are needed. The HUD comes from the presented frame (the swapchain): from its difference to the HUD-less colour the shader estimates how much of each pixel the HUD covers, and composes the HUD over the generated scene ([decision 0025](decisions/0025-compose-hud-with-estimated-transparency.md)).

## Generation (`crates/fg-gpu`)

For every moment `t` between the frames (1/3 and 2/3 at ×3) there are three passes:

1. **scatter**: every pixel of the current frame moves along its velocity to its position at time `t`; the nearest one by depth wins (`atomicMax`, key: 12 bits of log depth and the pixel number, so a frame has fewer than 2^20 pixels, the 20-bit pixel index).
2. **resolve**: decodes the winners into flow, depth and a "has a surface" flag, and drops background leaks.
3. **interpolate**:
   - holes: a thin crack takes the flow of its neighbour, a wide one (uncovered background) takes the flow of the farthest surface found by eight rays;
   - samples from the previous and the current frame along the flow; a sample whose depth does not match the found surface is not used for this pixel, and in holes the frame whose sample lies on the farther surface is used;
   - fall back to the nearest real frame when colour (compared after brightness matching, [decision 0026](decisions/0026-compare-taps-after-brightness-matching.md)) and depth disagree, fade out near screen borders;
   - the HUD of the real frame is composed over the result: opaque elements as they are, translucent ones over the moving scene.

With `learned_blend` set the third pass is replaced by four stages (`blend.rs`, [training](../training/README.md)): interpolation writes the generated frame, the flow and a 19-value feature vector per 8 x 8 cell (the workgroup is the cell, reduced in shared memory); three 3x3 convolutions (16, 16 and 3 channels, `blend_conv.comp`) run on the cell grid; `blend_apply.comp` upsamples the three logits bilinearly, takes a softmax and weighs the previous tap, the current tap and the generated frame per pixel, then runs the shared border, vignette and HUD steps (`tail.glsl`). The weights file is read when the generator is created; the frame size must be a multiple of 8. Without the key nothing of this runs and the output is unchanged.

Generation runs on two lanes (`generate.rs`): each owns its command buffers, fences, outputs and `FrameGen`. A frame uses the next idle lane; the game thread never waits for GPU work of an earlier frame, and with both lanes busy the frame goes out without generated frames (`generation-skipped` in `layer.log`). The store copy starts with an `ALL_COMMANDS` barrier, so overwriting a slot waits on the GPU for generation that still reads it.

## Layer (`crates/fg-layer`)

- **Present hook.** `vkQueuePresentKHR` copies the three buffers, starts generation and hands control back to the game. The swapchain gets spare images (`3N+4` for N generated frames: 10 at ×3).
- **Spare images.** The `deckfg-spares` thread (`spare_pool.rs`) takes them ahead of time, polling with `try_lock` on the queue lock, and keeps 3 ready. The hook only collects what is ready and never waits, so a frame that finds fewer images goes out with fewer generated frames.
- **Presenter and pacing.** The presenter thread executes presents on a schedule built by `pacing`: the interval between real frames is smoothed and generated frames sit at fractions of it. Two presents are never closer than `min_present_gap_micros`.
- **Frame rate control.** `real_fps_limit` holds the game at a set real rate (30 at ×3 on 90 Hz). Reading the Steam limit through `xprop` is not verified on the Deck, so set the limit explicitly. With `auto = true` the layer takes `target_fps` and picks no generation, ×2 or ×3 itself. `exact_fill` schedules the missing frames on the display grid (`fill.rs`); `fill_even` gives each slot its own moment (`even.rs`).
- **Profile.** Without `DECKFG_ENABLE=1` the layer is inactive. A game profile is a TOML file in `~/.config/deck-framegen/profiles/`, reloaded every 60 frames.
- **Watchdog.** `layer.log` gets "present stuck" when a present does not return for over a second.
- **Hooks on request.** `vkCmdDraw*`, `vkCmdDispatch*` and `vkCmdBeginRendering*` are hooked only when a capture is requested before the game starts (`DECKFG_FRAMES`, `dump_frames`).
- **Recording.** A burst of consecutive frames (`dump_burst`, `tools/deck/record-burst.sh`): the copy stage writes the inputs into a preallocated ring of cached host memory in the same command buffer, and a `SCHED_IDLE` thread writes the files. The game never waits for it: with no free slot the frame is skipped and listed in `dump-gaps.txt`. `dump_frames` is for one-off exploration of unknown games and slows the game.

Do not run it together with MAKO, lsfg-vk or OptiScaler FG.

## Code map

| Crate or folder | Purpose |
|---|---|
| `fg-gpu` | passes, resources, GLSL (SPIR-V is committed) |
| `fg-core` | logic that makes no Vulkan calls, each module tested alone |
| `fg-layer` | the layer for the game process, `cdylib`, `panic = unwind` (hooks catch panics and return the game to normal presenting) |
| `fg-bench` | runs recorded frames, measurements, image output |
| `quality/` | quality benchmarks and the golden hash (`gate.sh`) |
| `reference/` | Python reference the GPU output is checked against |
| `decky-plugin/` | control panel in Decky Loader |
| `site/` | landing page |

Where to look for a topic:

| Topic | Module |
|---|---|
| Finding the game's buffers | `crates/fg-layer/src/roles.rs` |
| Copying inputs into the ring | `crates/fg-layer/src/store.rs`, `copy_stage.rs` |
| Running the passes | `crates/fg-layer/src/generate.rs`, `generate_stage.rs` |
| Presenting on a schedule | `crates/fg-layer/src/schedule.rs`, `crates/fg-core/src/pacing.rs`, `presenter.rs` |
| Auto mode and fill planning | `crates/fg-core/src/auto_mode.rs`, `fill.rs`, `even.rs` |
| Spare swapchain images | `crates/fg-layer/src/spare_pool.rs` |
| Profile and settings | `crates/fg-core/src/config.rs`, `crates/fg-layer/src/profile.rs` |
| Logs, recording, retention | `crates/fg-layer/src/logger.rs`, `output.rs`, `recorder.rs`, `retention.rs` |
| Shaders | `crates/fg-gpu/shaders/*.comp` |
