# Performance

Observed on a Deck OLED in the RDR2 city, 90 Hz, ×3 (30 real fps become 90 shown), 2026-12-10. No raw trace is stored, so treat these as observations until the benchmark suite records them ([BENCHMARKS.md](BENCHMARKS.md)).

| | |
|---|---|
| Generation cost | ~3.7 ms GPU for two frames |
| Layer CPU per frame | 0.33 ms |
| Shown interval | p50 11.1 ms, p95 12-14 ms |
| Frames lost | 1-2% |
| Added latency | one real frame by design, not measured |

RDR2 is CPU-bound in forests and cities, so when real fps drops, shown fps drops with it. Targets: [BUDGETS.md](BUDGETS.md).

## Convolution cost

One 3x3 convolution with ReLU over a 1280x800 frame at 1/4 and 1/8 resolution, Deck OLED (RADV VANGOGH), GPU idle, no game running, three runs of 64 passes, milliseconds per pass. The runs differ by under 10%, except 32 channels in fp16 (4.6-5.7). Tool: `conv_cost` in `crates/fg-bench` (`--arithmetic single|half`). The kernel is untiled: one invocation writes all channels of a pixel, so 32 channels spill registers and say nothing about what an optimised kernel reaches.

| Resolution | Channels | fp32 | fp16 |
|---|---|---|---|
| 1/4 | 8 | 0.13 | 0.09 |
| 1/4 | 16 | 0.72 | 0.37 |
| 1/4 | 32 | 27.7 | 4.6-5.7 |
| 1/8 | 8 | 0.028 | 0.020 |
| 1/8 | 16 | 0.13 | 0.071 |
| 1/8 | 32 | 5.5 | 1.2 |

A network needs several layers, so the bound of 0.5 ms per generated frame (`learned-blend` spec) allows about three layers of 16 channels at 1/8 in fp16 (0.21 ms) or three layers of 8 channels at 1/4 (0.27 ms). The numbers do not include resampling, the blend pass or contention with the game.

## Learned blend, first training

Three 3x3 layers of 16 channels at 1/8 resolution choose per pixel between the previous frame, the current frame and the generated frame (softmax over three). RDR2, 34 training triplets (`run1`, `sweep2`, `sweep3`), constant-velocity flow, weights in fp16. Change against the generated frame before the HUD, negative is better; speckle is the share of isolated dots the real frame does not have. Three seeds differ by under 3 points on every cell. The test runs were read once, after the settings were fixed.

| Run | Role | Ghost | Band | Smear | Hero outline | Vertical edges | Speckle |
|---|---|---|---|---|---|---|---|
| `dawn1` (8) | validation | -49..-52% | -6..0% | -5..-3% | +0.4..+3.4% | +1.6..+2.5% | -34..-37% |
| `sweep5` (24) | validation | -46..-47% | -4% | +2..+8% | -1..0% | +8..+10% | -31..-33% |
| `gallop1` (8) | test | -46% | -17% | -10% | -21% | +2.9% | -24% |
| `run2` (6, night) | test | -52% | -10% | -29% | -7% | no edges | -57% |

With the moment of the generated frame as an input and examples at t = 1/3, 1/2 and 2/3 from the same bursts (weights `t_aware.bin`; change against the generator, validation runs only):

| Run | t | Ghost | Band | Smear | Hero outline | Vertical edges | Speckle |
|---|---|---|---|---|---|---|---|
| `dawn1` | 1/3 | -55% | -8% | +13% | -4% | +3% | -43% |
| `dawn1` | 1/2 | -43% | -2% | -8% | +1% | +1% | -31% |
| `dawn1` | 2/3 | -46% | -4% | +1% | -3% | -1% | -30% |
| `sweep5` | 1/3 | -41% | +1% | +22% | -1% | +1% | -37% |
| `sweep5` | 1/2 | -42% | -5% | -6% | -2% | +7% | -26% |
| `sweep5` | 2/3 | -42% | -4% | -5% | -3% | +12% | -20% |

At t = 1/3 the smear metric is worse on every clip. A sharpness loss and a more decisive weight choice (logits scaled by 2 or 4) did not fix it and gave back the gain in ghost and speckle. By eye on a night frame at t = 1/3 the difference was hardly visible.

On the three held-out pairs looked at by eye the network frame was judged clearly better: black dots and noise in foliage are gone, thin branches are slightly softer. The vertical-edge metric punishes that softening. A 1/4-resolution network, a per-pixel correction and a loss weighted to the outline and vertical edges gave the same picture. Cost on the Deck: three layers fit the 0.5 ms bound (see above); the blend pass is built (`learned_blend`). On the Mac the GPU result matches the PyTorch network within 2/255 on every pixel (`uv run --package fgtrain fg-parity-blend --weights <file>`); cost on the Deck below.

Cost of the learned blend on the Deck (RADV VANGOGH, 1280x800, one generated frame, 200 iterations, GPU time from timestamps; the hand-tuned path ran 2.45 to 2.63 ms in the same sessions):

| Stage | Time, ms |
|---|---|
| scatter and resolve | 0.94 |
| interpolation with the cell features (no border, vignette or HUD) | 2.43 in total with the two above |
| convolutions, layer 1 / 2 / 3 | +0.21 / +0.13 / +0.05 |
| apply (blend, border, vignette, HUD) | +0.38 |
| whole path | 3.2 |

The blend adds about 0.6 to 0.75 ms per generated frame against the 0.5 ms bound of the `learned-blend` spec. In RDR2 on the Deck (×3, 30 real fps held, two generated frames per job) the layer's own timestamps gave 3.34 ms per generated frame with the blend at frame 4200 of one session, against 1.72 to 1.87 ms per generated frame in earlier hand-tuned sessions: the cost under load is about twice the idle benchmark, so the overhead is about 1.5 ms per generated frame (one sample, not a controlled pair). Both lanes ran without skipped generation beyond 2 frames, and the screen showed 90 fps.

Three further shader changes (logits as a sampled image, four-channel vector loads with the input padded to 20 channels, four output channels per thread) left the output identical and the time unchanged within noise; the stage split is blurred because the barrier after interpolation also flushes its 8 MB of images, and that time lands on the first convolution. The remaining cost is memory traffic of the generated frame and flow (written and read once more) and the convolutions.

What brought the benchmark cost down from 66 ms: the channel counts as specialization constants (accumulators stay in registers, 40 ms to 0.2 ms for layer 1) and a subgroup sum for the cell features instead of a barrier tree (about 0.9 ms to 0.2 ms).
