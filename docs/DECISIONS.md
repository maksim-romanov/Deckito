# Decisions

Each decision: what we chose, why, and what would make us revisit it.

| # | Decision | Why | Revisit if |
|---|---|---|---|
| 1 | MIT licence, code written from scratch | Useful sources (FidelityFX SDK, afmf-linux, rife-ncnn) are MIT too; lsfg-vk v2 code cannot be copied (CC BY-NC-ND), the MAKO FG model is non-commercial | We want to take GPL code (OptiScaler, MAKO) |
| 2 | Goal: Steam Deck OLED only, a handheld | Resources are limited and this is the main criterion of the project | Another device appears to test on |
| 3 | First game: RDR2 on native Vulkan | The layer does not need DX12; on DX12 through vkd3d the Deck loses FPS | The game stops working on Vulkan |
| 4 | ~~Input is the picture only~~ **Replaced by 15:** input is the game's velocity and depth | The picture alone was not enough, see `ROADMAP.md` | Never |
| 5 | Interpolation; ×2, later ×3 (see 17) | Matches the display (45 to 90, 30 to 90) | Latency turns out to be unacceptable |
| 6 | Language: Rust (`ash`), layer and bench | The owner's wish; safety and tooling. It does not buy speed, the shaders are the same | The `ash`-based layer skeleton proves too fragile |
| 7 | Shaders: GLSL, SPIR-V is stored in the repository | The most mature path for RADV; builds without C++ | We need features GLSL lacks |
| 8 | Generation inside the game process (layer), not a separate host | Less synchronisation and fewer copies | Layer bugs crash the game too often |
| 9 | Python reference, the GPU is checked against it | First understand the algorithm, then optimise | The reference slows work down |
| 10 | 64-bit only | RDR2 and Hogwarts are 64-bit | A 32-bit game is needed |
| 11 | Success metric: quality no worse than MAKO and power no higher | The project goal is efficiency, not novelty | The goal changes |
| 12 | Game profiles are part of the core: one TOML per game, chosen by the executable name (or `DECKFG_PROFILE`), reloaded live | Different games need different settings; changing them without a restart is convenient | Parameters turn out too tied to one game |
| 13 | Currently the only profile is `rdr2`, and a profile holds settings only. The search for the velocity, depth and HUD-less buffers is fixed in code and tuned on RDR2 | The goal is RDR2 only. Other games need that search generalised (formats, velocity encoding, VKD3D-Proton) before a profile can be enough | A second game works with the search as it is, or the search moves into the profile |
| 14 | Core and bench language is Rust; the layer starts in Rust with a rollback rule to C++ (`vkroots`) if the Vulkan stubs prove too fragile | Language speed does not decide it: the heavy work is in shaders, the CPU part of the layer is under 1% of a frame. Rust was chosen for safety inside the game process; Lua is ruled out (garbage collector, interpreter) | The Rust layer needs more than a week for the skeleton or keeps crashing |
| 15 | The generator is built on the game's velocity and depth: scatter, resolve, interpolate | Sharp edges without losing resolution; other generators blurred the picture and left halos on outlines | The game stops providing these buffers |
| 16 | Native 1280x800 and 90 Hz, no upscaler | The main goal of the project: play without blur | Never |
| 17 | ×3 from 30 real frames on 90 Hz, `real_fps_limit` holds the game at 30 | The display is 90 Hz; more than 30 real frames at ×3 overloads the present queue | Auto selection is implemented as `auto` + `target_fps` (stepped) and `exact_fill` (exact fill up to the target). In a Deck test on 2026-12-11 manual ×3 (30 to 90) pleased the user more than Auto; manual mode stays the main one |
| 18 | Presents are at least 11.1 ms apart (`min_present_gap_micros`, default 11100); an interval derived from the smoothed frame time froze the game twice, the constant did not | A schedule counted from frame arrival gave 22, 0 and 11 ms intervals in every triple: the layer spends 10-18 ms generating and waiting for images | Real presentation times become available |
| 19 | A sample from a frame with a different surface (depth mismatch) is not used for that pixel | Removes the transparent copy of the character when the camera turns | Never |
| 20 | The minimap shows the real frame (`hold_circle`) | Its edges tore; there is no point in generating it | Never |
| 21 | Frame recording through a background thread | Writing to disk slowed the game, and motion in the recordings came out 2-4 times larger than in play | Never |
