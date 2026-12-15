# Roadmap

Goals and how they are measured: [GOALS.md](GOALS.md). Today: RDR2 at 1280x800 and 90 Hz without losing sharpness, ×3 from 30 real frames, ×2 where the game holds 45.

## Done

- Generator based on the game's velocity and depth (scatter, resolve, interpolate), ×2 and ×3.
- Vulkan layer: buffer copies, extended swapchain, presenter thread, even pacing (shown interval p95 12-14 ms).
- Optional vignette.
- Quality benchmarks on Deck recordings, golden hash, frame recording that does not slow the game.
- Decky panel, installer, log collection, release build.

## Next

Benchmarks come before heavy experiments and before a second game: every later decision rests on how we measure.

### Stability and rhythm (goals 1, 4)

1. **Cause of the hang with an interval derived from the smoothed frame time.** The game froze twice (the presenter thread waits for the GPU). The default is now a constant 11100 µs; a watchdog in the layer writes `present stuck` if the hang returns.
2. **The presenter must not block the game.** Move waiting for free images and generation out of the game thread: this matters for ×2 at 45 frames.
3. **Read the Steam limit automatically** (it currently uses the wrong X display). Auto mode (`auto`, `target_fps`, `exact_fill`) is ready; stepped mode is verified in the game, exact fill is not. Postponed: moving the image wait and the copies off the game thread.
4. **1-2% lost frames**: wait longer for a free image or keep more spare ones.
5. Check `VK_EXT_present_timing` in gamescope for real presentation times.

### Benchmarks (goals 3, 4; [BENCHMARKS.md](BENCHMARKS.md))

1. Synthetic scenes and a gate that runs without local dumps, in CI.
2. The environment (commit, profile, SteamOS, Proton, driver, game build) recorded in every result.
3. Deck measurements: a stored trace with a report (p50, p95, p99 of the shown interval, lost frames), GPU time by timestamps, power, a long run for heat and hangs, a latency method, the "do no harm" run.
4. A metric for the 30 Hz alternation of real and generated frames.
5. Scenes by motion type from several clips; development and held-out pairs; intervals per scene.
6. A blind A/B protocol for results the numbers cannot separate ([PERCEPTION.md](PERCEPTION.md)).
7. `scripts/check_docs.py` also checks tool names and decision statuses.

### Quality (goal 3)

1. **Seams along the borders of filled areas** when the camera turns; velocity candidates chosen by agreement between frames.
2. Extrapolation from the game's velocity and depth, gated as in [BENCHMARKS.md](BENCHMARKS.md).

### Games (goal 2)

1. The profile describes how to find the game's buffers (replaces [0013](decisions/0013-ship-single-rdr2-profile.md) when decided).
2. A second game as a test of the profile contract.
3. How to add a game, written from that experience.
4. Test on the Deck LCD (60 Hz) and decide what ×2 and ×3 mean there; decisions 0016-0018 assume 90 Hz.

## Tried and dropped

| Idea | Outcome |
|---|---|
| Optical flow from the picture, learned correction | 2-4 dB gain over averaging, training does not generalise; the game's vectors are better |
| Variants of the learned blend: 1/4 resolution, a per-pixel full-resolution correction, a loss weighted to the hero outline and vertical edges | no gain over the plain 1/8 blend; the flow and depth inputs, not the blend weights, limit the outline and thin objects |
| Shader tuning of the blend convolutions: logits as a sampled image, vector loads, four outputs per thread | output identical, time unchanged within noise; the blend adds 0.8 to 0.9 ms per generated frame on an idle Deck |
| Acceleration correction | 0.4-1 pixel, not worth a velocity buffer per frame |
| ×4, ×5 as the usual mode | fewer real frames, worse; still available through `generated_frames` |
| Vignette and a border at the screen edges | worse metric |
| Depth in the pixel neighbourhood to hide a sample | no change |
| 3×3 median of the flow | +0.4% tolerance-band error, better on 3 of 20 pairs |
| Per-pixel flow choice by agreement of the two taps | -0.6%, 18 extra taps per pixel; not worth the cost |
| Averaging several similar flow variants | about 1% |
| Scatter each pixel into the 2×2 cells around its target instead of one | no change on 80 fast-turn and run triplets (tolerance band +0.1%, vertical edges -0.2%); cracks are not the cause of smeared thin objects |
