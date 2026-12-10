# Research notes (2026-12-07)

Summary of four agent reports. Labels: **[V]** confirmed by a source, **[M]** from memory, **[E]** estimate. Check the numbers before relying on them.

## State of the art
- DLSS 4 splits the network into two parts: the heavy one runs once per frame pair, the light one for each generated frame (about 1 ms at 4K on an RTX 5090, tensor cores) [V] https://research.nvidia.com/labs/adlr/DLSS4
- FSR 3 FG is open in the FidelityFX SDK (MIT): optical flow + interpolation + swapchain replacement for pacing; HUD handled in three ways; a base of 60 FPS or more is recommended [V] https://gpuopen.com/manuals/fidelityfx_sdk/techniques/super-resolution-interpolation/ and https://github.com/GPUOpen-LibrariesAndSDKs/FidelityFX-SDK
- FSR 4 ML FG is RDNA4 only [V] https://gpuopen.com/learn/amd-fsr-redstone-developers-neural-rendering/
- Game motion vectors are useful but not sufficient (shadows, reflections, HUD) [V] https://research.nvidia.com/labs/adlr/DLSS4 and https://sgvr.kaist.ac.kr/?p=4476

## Models for a small budget
- ANVIL (2026): convolutional U-Net with 0.86-2.7 M parameters, no learned flow [V] https://arxiv.org/html/2603.26835v2
- Mob-FGSR (SIGGRAPH 2024): warping by game vectors and depth, no neural network [V] https://mob-fgsr.github.io
- GFFE (Intel): extrapolation without a G-buffer [V] https://arxiv.org/abs/2406.18551
- RIFE (MIT), IFRNet (MIT), EMA-VFI and VFIMamba (Apache-2.0) are too heavy for 2-3 ms [E]

## Projects and references
- `afmf-linux` (MIT, C, 2026): Vulkan layer, FidelityFX optical flow in GLSL, 8 or 16 pixel blocks, warp by half the vector, HUD mask, write and present threads, pacing regulator. Not tested on Steam Deck; one developer; numbers not rechecked [V from code]
- FidelityFX SDK: flow and interpolation shaders are MIT; the layer code is for Windows [V]
- lsfg-vk v2+: CC BY-NC-ND, cannot be copied; v1.0.0 is MIT, but its shaders come from a paid program [V]
- Rust: layer frameworks `EHfive/ash-layer` and `exellian/vulkan-layer-rs`, both young [V from description]; there is no ready Rust project on this topic

## Deck hardware
- No cooperative matrix on RDNA2 [V, partly] https://docs.vulkan.org/features/latest/features/proposals/VK_KHR_cooperative_matrix.html
- Integer dot product is in Vulkan 1.3; check availability on the Deck with `vulkaninfo` [needs checking]
- Budget estimate: 2-5 ms per frame, closer to 3 [E]

## Pitfalls (from the projects)
- Too few swapchain images under gamescope; replace FIFO with MAILBOX
- Two frame generation layers conflict
- vkd3d can take all compute queues
- Allocations in the present hook on the game thread

## Pretrained models as a quality ceiling (2026-12-07, Mac, CPU)

Same clips and frame triples as in `ROADMAP.md` (width 480, input i and i+2, reference i+1). PSNR gain over averaging, mean over `part2`, `forest_fog`, `horse_rain`. The research code was removed from the tree (last version in commit f6439cf).

| Model | Gain, dB | Parameters (from file size) | Operations per 1280x800 frame |
|---|---|---|---|
| Our classical method (DIS + two flows + static pixels) | +2.6 | no training | small |
| RIFE 4.26 | +1.5 | about 5 M | 24 GMAC |
| RIFE 4.25 lite | +0.4 | about 5 M | not measured |
| IFRNet-S | **+4.7** | about 2.8 M | 117 GMAC |
| IFRNet | +4.8 | about 5 M | 206 GMAC |
| IFRNet-L | +5.0 | about 20 M | not measured |
| EMA-VFI small | +4.8 | about 14 M | 234 GMAC |
| EMA-VFI | +4.9 | about 64 M | not measured |
| VFIMamba | not run | needs the CUDA package `mamba_ssm` | not measured |

Caveats: RIFE may have lost because of run settings (scale, padding), which I did not tune. IFRNet and EMA are trained for PSNR while RIFE is trained for appearance, so PSNR favors them. The video is compressed by YouTube. CPU time on the Mac does not carry over to the Deck.

Deck budget: RDNA2 with 8 CUs gives about 0.8 TMAC/s at peak FP32 (estimate from the spec, not measured), so 117 GMAC is about 150 ms against a target of 2-3 ms.
