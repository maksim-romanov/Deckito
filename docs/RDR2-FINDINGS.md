# RDR2 (Vulkan, Proton) frame structure — measured on Steam Deck

Diagnostic layer: `crates/fg-layer` (`DECKFG_ENABLE=1`, reports on `DECKFG_FRAMES`, pixel dumps on `DECKFG_DUMP_FRAMES` or `~/.config/deck-framegen/dump_frames`). Output in `~/deckfg-diag/<pid>/`.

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

## Quality of the motion field (HUD-less colour, warp previous to current, PSNR dB)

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

## HUD mask

`|swapchain - HUD-less|` has median 0.0012 (8-bit rounding), HUD pixels are 4-5% of the frame with difference up to 0.3-0.6. The mask is exact and free: take HUD pixels from the real frame, everything else from the interpolated HUD-less frame.

## Caveats

- Image layouts are tracked from barriers and render-pass final layouts; `img11531` (`B8G8R8A8`) read back as garbage, probably compressed/other layout, and is not used.
- Image serials and ids change between runs; identification must use format, size and pass order.

## GPU passes (fg-gpu, measured with fg-bench on the Deck, no game running)

Two compute passes: `refine.comp` (game velocity as prior, integer SAD search over a shared-memory tile plus parabola subpixel, one vector per 8x8 block) and `interpolate.comp` (two-tap warp at time t, consistency fallback to blend, HUD restored from the presented frame by mask). Numpy mirror: `reference/src/fgref/mvgen.py`; GPU against mirror: 51.5 dB, 0.13% of pixels differ by more than 2/255.

| Search radius | GPU time per generated frame, 1280x800 |
|---|---|
| 1 | 0.71 ms |
| 2 | 0.98 ms |
| 3 | 1.96 ms |

First version without the shared-memory tile and subgroup reduction: 1.0 / 2.2 / 5.1 ms.

Power while the passes ran back to back: APU 15 W at 1600 MHz against 3 W idle. At 40 generated frames per second the duty is about 4%, so the added cost is estimated at about 12 mJ per generated frame (roughly 0.5 W); not yet measured in the game.

Not done yet: depth-aware occlusion handling, triplet ground truth for quality, presenting the generated frame from the layer.

## Depth rule for occlusions

When the depth at the previous-frame sample differs from the depth at the current-frame sample by more than 10-30% (relative, smoothstep), only the current sample is used. Depth is reverse-Z, so the relative difference needs no near-plane value. On the fast-pan pair 0.8% of pixels change and the blocky ghosts around a standing person disappear (checked by eye, no ground truth yet).

Deck, with the depth rule: radius 1 0.82 ms, radius 2 1.08 ms per generated frame. GPU against numpy mirror: 51.4 dB.

Next data to record: three consecutive frames (copy of velocity, depth, HUD-less colour and swapchain for N-1, N, N+1) so the middle frame is real ground truth. `~/.config/deck-framegen/dump_frames` on the Deck is set to 7000-7002, 9000-9002, 11000-11002.

## In-game dry run (layer generating, not presenting), 2026-12-08

Generation GPU time in the game: 1.25-1.30 ms average per frame (radius 2, with depth rule); input copy 0.28 ms CPU. No errors, game stable.

In-game GPU output against the numpy mirror on the same recorded frames: 56.5-59.0 dB, at most 0.43% of pixels differ by more than 2/255, so the layer path (layouts, views, depth sampling, swapchain read) is correct.

Quality on three consecutive frames (build B from A and C with gap of two real frames, compare with real B; harder than real use, a lower bound; `reference/src/fgref/triplet_eval.py`):

| Frames | Motion over the gap | Plain average | Flow, no depth | Flow + depth |
|---|---|---|---|---|
| 7000-7002 | 7 px | 25.9 dB | 39.2 dB | 39.2 dB |
| 9000-9002 | 20 px | 24.1 dB | 25.8 dB | 25.7 dB |
| 11000-11002 | 3 px | 29.3 dB | 38.8 dB | 38.8 dB |

Slow and medium motion is near-indistinguishable (39 dB). Fast camera pans are weak: flow barely beats averaging, and the depth rule changes nothing measurable on these triplets.
