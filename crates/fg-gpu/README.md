# fg-gpu

Vulkan compute passes of the frame generator, independent of any game or layer: scatter, resolve, interpolate. GLSL in `shaders/`, SPIR-V is committed (rebuild with `glslangValidator -V`). Output must match the CPU reference in `reference/` and the golden hash in `quality/`. How the passes work: [docs/ARCHITECTURE.md](../../docs/ARCHITECTURE.md).
