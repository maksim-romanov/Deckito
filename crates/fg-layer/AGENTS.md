# fg-layer

The layer that runs inside the game process. Overview: `docs/ARCHITECTURE.md`. Hook and `unsafe` rules: `.claude/rules/rust-unsafe-ffi.md`.

- `QUEUE_LOCK` serialises the game's queue use, acquire and present while presentation is on; the present hook holds it through copy, plan, generate and blit.
- The crate is `panic = unwind` so a hook can catch a panic and return the game to normal presenting.
- Timing series are sampled one call in sixteen; do not add per-call atomics to hooks.
- Tests drive the layer through the loader interface against a fake next layer (`src/tests.rs`).
