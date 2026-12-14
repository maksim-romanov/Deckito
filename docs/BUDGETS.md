# Resource budgets

Targets for the Deck. Observed values: [PERFORMANCE.md](PERFORMANCE.md).

| Resource | Target | How to measure |
|---|---|---|
| GPU for a pair of generated frames | at most 4 ms at 1280x800 | Vulkan timestamp queries around each pass |
| CPU per frame in the layer | under 0.4 ms | timing of the present hook |
| Allocations on the hot path | 0 | review; no automatic check yet |
| Memory on top of the game | under 100 MB | `/proc/<pid>/smaps`, Vulkan memory budget |
| Threads | few helper threads (presenter, spare pool, watchdog, logger), low priority | thread list |
| Power | not measured yet; the first measurement sets the floor | whole-device power: battery discharge at fixed brightness, amdgpu `hwmon` |
| Quality | no worse than the last release on the same clips | PSNR, SSIM, LPIPS, HUD area separately ([BENCHMARKS.md](BENCHMARKS.md)) |
| Stability | no hang in an hour-long session | the `present stuck` line in the log; no recorded run yet |
| Shown interval | p95 at most 14 ms (provisional, set from the first observations) | stored trace of presents; see [BENCHMARKS.md](BENCHMARKS.md) |
| Lost frames | at most 2% (provisional) | counted from the same trace |

Ways to save cost:
- motion field at quarter resolution;
- FP16 wherever possible;
- merged passes, fewer memory accesses;
- the flow is reused between frames;
- a governor lowers quality when a frame runs late;
- generation is skipped in static scenes and on scene cuts.

Bandwidth reference: about 88 GB/s shared by everything, 55-60 GB/s really available to compute. One pass over an RGBA8 1280x800 frame reads 4 MB.
