# Roadmap

Goal: RDR2 at 1280x800 and 90 Hz without losing sharpness, ×3 from 30 real frames, ×2 where the game holds 45.

## Done

- Generator based on the game's velocity and depth (scatter, resolve, interpolate), ×2 and ×3.
- Vulkan layer: buffer copies, extended swapchain, presenter thread, even pacing (shown interval p95 12-14 ms).
- Circles that show the real frame (minimap), optional vignette.
- Quality benchmarks on Deck recordings, golden hash, frame recording that does not slow the game.
- Decky panel, installer, log collection, release build.

## Next (by value)

1. **Cause of the hang with an interval derived from the smoothed frame time.** The game froze twice (the presenter thread waits for the GPU). The default is now a constant 11100 µs; a watchdog in the layer writes `present stuck` if the hang returns.
2. **The presenter must not block the game.** Move waiting for free images and generation out of the game thread: this matters for ×2 at 45 frames.
3. **Read the Steam limit automatically** (it currently uses the wrong X display). Auto mode (`auto`, `target_fps`, `exact_fill`) is ready; stepped mode is verified in the game, exact fill is not. Postponed: moving the image wait and the copies off the game thread.
4. **1-2% lost frames**: wait longer for a free image or keep more spare ones.
5. **Seams along the borders of filled areas** when the camera turns; velocity candidates chosen by agreement between frames.
6. Check `VK_EXT_present_timing` in gamescope for real presentation times.

## Tried and dropped

| Idea | Outcome |
|---|---|
| Optical flow from the picture, learned correction | 2-4 dB gain over averaging, training does not generalise; the game's vectors are better |
| Acceleration correction | 0.4-1 pixel, not worth a velocity buffer per frame |
| ×4, ×5 as the usual mode | fewer real frames, worse; still available through `generated_frames` |
| Vignette and a border at the screen edges | worse metric |
| Depth in the pixel neighbourhood to hide a sample | no change |
| 3×3 median of the flow | +0.4% tolerance-band error, better on 3 of 20 pairs |
| Per-pixel flow choice by agreement of the two taps | -0.6%, 18 extra taps per pixel; not worth the cost |
| Averaging several similar flow variants | about 1% |
