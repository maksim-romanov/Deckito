# Resource budgets

Targets and measurements on the Deck (RDR2, city, 90 Hz, ×3, 2026-12-10).

| Resource | Target | How to measure |
|---|---|---|
| GPU for a pair of generated frames | at most 4 ms at 1280x800 (measured 3.7 ms) | Vulkan timestamp queries around each pass |
| CPU per frame in the layer | under 0.4 ms (measured 0.33 ms) | timing of the present hook |
| Allocations on the hot path | 0 | review; no automatic check yet |
| Memory on top of the game | under 100 MB | `/proc/<pid>/smaps`, Vulkan memory budget |
| Threads | few helper threads (presenter, spare pool, watchdog, logger), low priority | thread list |
| Power | no more than MAKO at the same FPS | amdgpu `hwmon` (power), to be checked on the Deck |
| Quality | no worse than MAKO on the same clips | PSNR, SSIM, LPIPS, HUD area separately |

Ways to save cost:
- motion field at quarter resolution;
- FP16 wherever possible;
- merged passes, fewer memory accesses;
- the flow is reused between frames;
- a governor lowers quality when a frame runs late;
- generation is skipped in static scenes and on scene cuts.

Bandwidth reference: about 88 GB/s shared by everything, 55-60 GB/s really available to compute. One pass over an RGBA8 1280x800 frame reads 4 MB.

Added after measurements: shown interval p95 at most 14 ms (measured 12-14), lost frames at most 2% (measured 1-2%).
