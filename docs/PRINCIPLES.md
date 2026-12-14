# Principles

Binding for every change. Where rules conflict, the priorities in section 1 decide.

## 1. Priorities

In descending order:

1. Stability of the game process.
2. Smoothness and input latency of the real frames.
3. Quality of the shown frames.
4. Memory and power.

When quality conflicts with smoothness, the generated frame is skipped and the real frame is shown. A skipped frame is counted and logged.

When speed conflicts with readability, a measurement decides in the hot zone and readability wins elsewhere (`docs/CODE_STYLE.md`, part C).

## 2. Product

1. The layer must not make the game worse than it is without the layer.
2. The game's render thread does no waiting and no allocation for the layer. Each new wait is measured and justified before it is added.
3. Failure is safe: a panic never crosses the Vulkan boundary; on error or an unknown environment the layer passes real frames through unchanged.
4. Fewest artifacts. Velocity and depth buffers are found by a heuristic (`roles.rs`) and uncovered areas are guessed, so some artifacts are unavoidable; documents state this and do not claim otherwise.
5. A frame is judged by viewing it. A metric selects candidates and never replaces viewing.
6. Behaviour is visible in logs and documents. Production defaults are quiet (`logging`, `telemetry`, `recorder` off) and documented.
7. A feature is added only if its measured benefit exceeds its cost in code, memory and time.
8. Unknown SteamOS, Proton, driver or game versions must not cause a crash.

## 3. Verification

1. Order: simulation, then test, then Deck.
2. Simulation: recorded traces and frames (`fill_study`, `fg-bench`, quality metrics). Recordings stay local. Every experiment has a name and a command.
3. Test: pin behaviour before changing it. Tests are deterministic. `quality/gate.sh` guards generator output with a golden hash; it is updated only for a deliberate quality change, with the reason in the commit.
4. Deck: the final decision is a measurement in the game with the same profile and scene. One variable changes per experiment.
5. A change is called an optimisation only with numbers before and after.
6. Numbers refer to the Deck, not to a development machine.

## 4. Engineering rules

1. Code, identifiers, comments, documents, commits, logs and config keys are English only.
2. Lint counts only go down (`.lint-baseline` in the pre-commit hook, `.lint-baseline-python` also in CI). A lint at zero becomes `deny`.
3. One `unsafe` operation per block, with a `// SAFETY:` comment naming the invariant.
4. A refactor does not change behaviour: tests and the gate are green before and after.
5. Commits are small, brief and describe what and why.

Code style, readability rules and the vocabulary: `docs/CODE_STYLE.md`, `docs/GLOSSARY.md`.

## 5. Technology

| Area | Choice |
|---|---|
| Layer | Rust 2021, Cargo workspace: `fg-layer` (Vulkan layer, `cdylib`), `fg-core` (logic without Vulkan calls), `fg-gpu` (compute passes), `fg-bench` (offline bench) |
| Graphics API | Vulkan through `ash` 0.38; implicit layer loaded by the loader into the game process |
| Shaders | GLSL compute (`crates/fg-gpu/shaders/*.comp`) compiled to checked-in SPIR-V |
| Target | `x86_64-unknown-linux-gnu`, glibc 2.31, built with `cargo zigbuild` |
| Games | Windows games under Proton (DXVK, VKD3D-Proton) and native Vulkan |
| Offline tools | Python 3.12+, `uv`, `ruff` (all rules), `ty`; `reference/` (`fgref`), `quality/`, `tools/` |
| Deck UI | Decky Loader plugin (`decky-plugin/`, TypeScript, Python backend) |
| CI | fmt, `clippy -D warnings`, tests, shader check, docs check, shellcheck, Python (format, `ty`, ratchet, tests), plugin and site checks |

## 6. Target hardware

| Item | Value |
|---|---|
| Device | Steam Deck OLED and LCD, SteamOS 3.x (Arch, gamescope), Proton. The LCD is a target but not tested yet |
| Compute | one APU: 4 Zen 2 cores (8 threads), RDNA 2, 8 compute units |
| Memory | 16 GB shared by CPU and GPU; one 1280x800 image is about 4 MB of the game's memory |
| Power | one CPU and GPU budget up to 15 W; the tuned games are CPU-bound |
| Display | 1280x800; OLED 90 Hz, presentation slot 11.11 ms; LCD 60 Hz, slot 16.67 ms |
| Game frame | 30 real frames per second (33.3 ms) |

Consequence: work on the game thread stays well under 1 ms per real frame. A presentation slot longer than the display slot (11.11 ms on the OLED) breaks the rhythm.

Goals and how they are measured: [GOALS.md](GOALS.md).
