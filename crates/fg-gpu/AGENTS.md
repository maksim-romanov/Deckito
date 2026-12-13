# fg-gpu

Compute passes of the generator. Overview: `docs/ARCHITECTURE.md`.

- SPIR-V is committed next to the GLSL. After a shader change run `crates/fg-gpu/shaders/build.sh`, commit the result, and run `bash quality/gate.sh`; CI fails on stale SPIR-V.
- A deliberate change of generated output updates `quality/golden.sha256` in its own commit, with the reason.
- The scatter key packs 12 bits of log depth and the pixel number, so a frame has at most 2^20 pixels.
- Output must match the CPU reference in `reference/`.
