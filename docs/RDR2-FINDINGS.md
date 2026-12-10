# RDR2 (Vulkan, Proton) frame structure — measured on Steam Deck

Diagnostic layer: `crates/fg-layer` (`DECKFG_ENABLE=1`, reports on `DECKFG_FRAMES`, pixel dumps on `DECKFG_DUMP_FRAMES` or `~/.config/deck-framegen/dump_frames`). Output in `~/.local/state/deck-framegen/logs/<pid>/`.

## What the game exposes

| Resource | Format | Size | How to find it |
|---|---|---|---|
| Velocity | `R16G16_SFLOAT` | 1280x800 | colour attachment of the G-buffer pass; written by many later passes; stable image across frames |
| Depth | `D32_SFLOAT_S8_UINT` | 1280x800 | most-used depth attachment; reverse-Z, values 0..~0.012 |
| HUD-less final colour | `B10G11R11_UFLOAT_PACK32` | 1280x800 | written by the pass right before the pass that draws into the swapchain image |
| Scene HDR | `R16G16B16A16_SFLOAT` | 1280x800 | many small passes (lighting, forward, post) |
| Swapchain | `B8G8R8A8_UNORM` | 1280x800 | HUD is drawn last (about 20 draws) straight into it |

The game renders natively at 1280x800 (no upscaling). Swapchain: MAILBOX, 3 images.

## Velocity buffer

- Units are pixels, scale exactly 1.0, sampling convention: `previous(x) = current at x + v(x)` (best PSNR at scale 1.0, sign +).
- Covers camera motion for every pixel, not only dynamic objects.
- Correlation with DIS flow 0.98 (x) and 0.90 (y); median difference 0.33 px.
- Weak spot: foliage and tree edges (alpha-tested, wind-animated geometry).

## HUD mask

`|swapchain - HUD-less|` has median 0.0012 (8-bit rounding), HUD pixels are 4-5% of the frame with difference up to 0.3-0.6. The mask is exact and free: take HUD pixels from the real frame, everything else from the interpolated HUD-less frame.

## Caveats

- Image layouts are tracked from barriers and render-pass final layouts; `img11531` (`B8G8R8A8`) read back as garbage, probably compressed/other layout, and is not used.
- Image serials and ids change between runs; identification must use format, size and pass order.

## Current pipeline and how to reproduce

Passes: `scatter.comp` (each current pixel moves along its own velocity to its place at t, nearest depth wins via `atomicMax`), `resolve.comp` (decodes the winners, drops background leaks), `interpolate.comp` (holes take the background flow around them, two-tap warp at t, colour and depth fallbacks, taps off screen use the other frame, HUD restored by mask). The numpy mirror in `reference/src/fgref/mvgen.py` still models the earlier dilate-based pipeline.

| Check | Command (from `reference/`) |
|---|---|
| GPU output against the mirror (distribution gate, moving pairs) | `python -m fgref.gpu_match ../data/diag/142259 5400 8760 9240` |
| Gate catches injected faults (t, flow sign, flow scale 3%, HUD threshold) | `python -m pytest tests/test_gate.py` |
| Quality on triplets (direct velocity; `--chained` for the old variant) | `python -m fgref.triplet_eval ../data/diag/108641 7000 9000 11000` |

Gate: after 8-bit quantisation of the mirror, at most 0.02% of pixels differ by more than 2/255, 0.001% by more than 8/255, mean difference at most 0.05/255. Measured on seven live pairs of run 142259: 0.000-0.003%, mean 0.006-0.012/255. Pairs with mean motion under 2 px hide flow errors and are flagged.

## Triplet quality (dumps 108641, one session, three triplets)

Build B from A and C (gap of two real frames, harder than live use). PSNR excludes HUD pixels.

| Frames | Motion | Plain average | Flow | Flow + depth rule |
|---|---|---|---|---|
| 7000-7002 | 7 px | 25.90 dB, SSIM 0.451 | 38.90 dB, SSIM 0.951 | 38.89 dB, SSIM 0.951 |
| 9000-9002 | 20 px | 24.08 dB, SSIM 0.649 | 26.20 dB, SSIM 0.809 | 26.18 dB, SSIM 0.810 |
| 11000-11002 | 3 px | 29.28 dB, SSIM 0.766 | 39.56 dB, SSIM 0.952 | 39.55 dB, SSIM 0.952 |

Slow and medium motion are near 39 dB. Fast pans are weak. The depth rule changes nothing measurable (at most 0.02 dB); the ghost removal it was introduced for was judged by eye only. Three triplets from one session are not a scene distribution.

## Why older numbers disagreed

The `generated` dumps of runs 108641 and 137963 come from earlier builds of the shader (block refine, then fallback to blend). Comparing them with the current mirror gave 29-48 dB on moving pairs. Run 142259 was dumped by the build whose fallback was the blend; the mirror with that fallback reproduces it at 58.4-58.9 dB (the 8-bit ceiling) on all seven pairs, so the layer path feeds the same data as the dumps.

## Timing and power

Not re-measured for the current build. In-game numbers below are from earlier builds and cover only the two compute passes, not the input copies and the blit.

## Historical (old builds, not reproducible with the current code)

### Motion field with block refine (removed algorithm) (HUD-less colour, warp previous to current, PSNR dB)

| Method | slow pan (10 px/frame) | fast pan (40 px/frame) |
|---|---|---|
| no warp | 24.0 | 18.0 |
| game velocity as is | 36.5 | 26.0 |
| DIS ultrafast (3-5 ms CPU) | 36.9 | 29.4 |
| DIS medium (27 ms CPU) | 39.3 | 30.9 |
| velocity + 8x8 block refine, radius 2 | 39.2 | 28.6 |
| velocity + 8x8 block refine, radius 5 | 39.7 | 30.5 |
| velocity + 4x4 block refine, radius 2 | 40.9 | 29.5 |

Game velocity as the search prior gives DIS-medium quality with a tiny search window, so flow estimation stops being the dominant cost. Two frame pairs only; needs more.

### GPU passes of the block-refine build (fg-gpu, measured with fg-bench on the Deck, no game running)

Two compute passes: `refine.comp` (game velocity as prior, integer SAD search over a shared-memory tile plus parabola subpixel, one vector per 8x8 block) and `interpolate.comp` (two-tap warp at time t, consistency fallback to blend, HUD restored from the presented frame by mask). Numpy mirror: `reference/src/fgref/mvgen.py`; GPU against mirror: 51.5 dB, 0.13% of pixels differ by more than 2/255.

| Search radius | GPU time per generated frame, 1280x800 |
|---|---|
| 1 | 0.71 ms |
| 2 | 0.98 ms |
| 3 | 1.96 ms |

First version without the shared-memory tile and subgroup reduction: 1.0 / 2.2 / 5.1 ms.

Power while the passes ran back to back: APU 15 W at 1600 MHz against 3 W idle. At 40 generated frames per second the duty is about 4%, so the added cost is estimated at about 12 mJ per generated frame (roughly 0.5 W); not yet measured in the game.

Not done yet: depth-aware occlusion handling, triplet ground truth for quality, presenting the generated frame from the layer.

### Depth rule (first version)

When the depth at the previous-frame sample differs from the depth at the current-frame sample by more than 10-30% (relative, smoothstep), only the current sample is used. Depth is reverse-Z, so the relative difference needs no near-plane value. On the fast-pan pair 0.8% of pixels change and the blocky ghosts around a standing person disappear (checked by eye, no ground truth yet).

Deck, with the depth rule: radius 1 0.82 ms, radius 2 1.08 ms per generated frame. GPU against numpy mirror: 51.4 dB.

Next data to record: three consecutive frames (copy of velocity, depth, HUD-less colour and swapchain for N-1, N, N+1) so the middle frame is real ground truth. `~/.config/deck-framegen/dump_frames` on the Deck is set to 7000-7002, 9000-9002, 11000-11002.

### In-game dry run (layer generating, not presenting), 2026-12-08

Generation GPU time in the game: 1.25-1.30 ms average per frame (radius 2, with depth rule); input copy 0.28 ms CPU. No errors, game stable.

In-game GPU output against the numpy mirror on the same recorded frames: 56.5-59.0 dB, at most 0.43% of pixels differ by more than 2/255, so the layer path (layouts, views, depth sampling, swapchain read) is correct.

Quality on three consecutive frames (build B from A and C with gap of two real frames, compare with real B; harder than real use, a lower bound; `reference/src/fgref/triplet_eval.py`):

| Frames | Motion over the gap | Plain average | Flow, no depth | Flow + depth |
|---|---|---|---|---|
| 7000-7002 | 7 px | 25.9 dB | 39.2 dB | 39.2 dB |
| 9000-9002 | 20 px | 24.1 dB | 25.8 dB | 25.7 dB |
| 11000-11002 | 3 px | 29.3 dB | 38.8 dB | 38.8 dB |

Slow and medium motion is near-indistinguishable (39 dB). Fast camera pans are weak: flow barely beats averaging, and the depth rule changes nothing measurable on these triplets.

### Presenting generated frames in the game, 2026-12-09

State: `mode = present`, `force_fifo = true`, Vulkan, gamescope session. Display flips per second (gamescope `backend_info`, "Total Presents Completed", see `tools/deck/measure-flips.sh`):

| Mode | Flips/s |
|---|---|
| layer off | 44-48 |
| layer on | 58-63 (layer presents ~82/s, real 41-42/s) |

About half of the generated frames reach the display: +35-40% smoothness, not 2x.

Measurement notes:
- PipeWire capture and `gamescopectl screenshot` return the newest commit, so a generated frame presented before the real one is never seen (red-first 0/40, red-last 40/40, real frame painted red 40/40). Not valid for counting generated frames.
- The `fps=` line in gamescope's `stats.pipe` is not the displayed rate (49 with ~40 presents).
- gamescope output is readable: `journalctl --user -u gamescope-session`; no per-commit decisions are logged by this build.

Ruled out by flips: gap between the two presents (1-21 ms), present style (`immediate_present`, worker thread), `present_via_top`, layer order (layer above gamescope WSI via `VK_INSTANCE_LAYERS`), the gamescope fps limiter (0/60/90/120), missed vblanks (0 in the journal).

What moves the number: `real_delay_micros = 22000` gives 70 flips/s, but the generated frame then stays 22 ms and the real one 2 ms (uneven pacing), so it is off by default.

Isolated stand (headless gamescope + vkcube + `synthetic = true`) shows extra presents displayed, so the loss is specific to the DRM session. Backend counters do not work on the headless backend.

Open: why gamescope displays only ~half of the extra commits; candidates are `VK_EXT_present_timing` feedback per present and display-timed pacing as in FSR3 frame interpolation.

### Game-side tuning, 2026-12-09

- `PROTON_NO_NTSYNC=1` in the launch option: real fps 28.6 -> 38.5 at the same spot (p50 frame 35 -> 25 ms, longest frame 66 -> 40-52 ms). GE-Proton11 enables ntsync by default; it hurts RDR2 here.
- Lower treeQuality (Low), lodScale 0.60, grassLod 0.30-0.60 added about 5 fps in dense forest; grassLod 0.30 showed grass popping under the feet, 0.60 is the compromise.
- ssao Low plus negative ped/vehicle LodBias produced visible noise on generated frames; reverted.
- vm.page-cluster 0 / swappiness 150 / watermark_scale_factor 125 and pinning the Rockstar helpers to one thread did not change the fps.

### Triple generation and pacing, 2026-12-10

- ×3 (`generated_frames = 2`) at 30 real fps: shown 90/s, generation 3.7 ms GPU per pair, CPU 0.33 ms per frame. `real_fps_limit = 30` is needed: with ~34 real fps the queue overflowed and 37% of frames were degraded (2.2% with the cap).
- Presents were timed from the arrival of the real frame, but the hook then spent 10-18 ms generating and waiting for images, so each real frame had one 22 ms and one near-zero shown interval (over 16 ms: ~590 of 600). Spacing the presents by one slot (`interval / (N+1)`): p95 shown interval 21 -> 12-14 ms, lateness p95 10 -> 1-3 ms.
- The latest layer build with the automatic gap froze the game twice (presenter thread stuck in a GPU wait, `shown=0`); the previous build with `min_present_gap_micros = 11100` in the profile ran 20000 frames. Cause not found; the default is now a constant 11100 us and a watchdog logs `present stuck` if a present does not return for a second.
- Recorded frames at real speed (writer thread): turn 90-116 px/frame median motion, run 17-28, so camera turns are as fast as in the old dumps.
- A generated frame showed a see-through copy of the character during a turn: the tap in the previous frame hit the character while the flow belonged to the sky. Fixed by hiding taps whose depth differs from the resolved surface.
- Real fps fell from 30 to 23 on battery with 0.4 GB free RAM and 4 GB swap; play on the charger.

