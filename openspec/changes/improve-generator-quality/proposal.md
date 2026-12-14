# Proposal

## Why

The HUD is cut out of the generated frame by a hard colour threshold plus hand-placed `hold_circle` regions. The result is ugly: the translucent minimap tears, a seam runs along the border of every cut-out, and every new HUD element needs coordinates. A study of two open-source competitors (Ghostframe, Syluxium Motion) and measurements on our own recordings show the HUD can be recomposed from data we already copy, with no regions to place. The same study left a list of cheap quality ideas and one expensive one (a small convolutional blend) that need a place in the spec before work starts.

## What Changes

- The HUD is recomposed over the generated scene using a per-pixel transparency estimated from the presented frame and the game's colour without HUD. Measured on 20 recorded triples: HUD-area PSNR 20.44 → 21.45 dB with the same output outside the HUD.
- **BREAKING**: `hold_circle` is removed (no measurable gain over the threshold: 20.48 vs 20.44 dB).
- **BREAKING**: `hud_threshold` is replaced by `hud_tolerance` (the noise the game adds after the HUD-less copy); the meaning changes from a cut-off to a tolerance.
- A learned blend (a small convolutional network that replaces hand thresholds when mixing the warped frames) is specified as optional, off by default, and gated on a measured cost and a measured gain. ROADMAP records an earlier learned correction that was dropped, so this starts with a cost measurement on the Deck, not with training.
- Other candidate improvements from the study (per-pixel vector choice by two-sided agreement, a vector median, a brightness-robust matching cost, synthetic ground-truth scenes for the quality gate) are evaluated one by one with the same harness and adopted only on a measured gain.

## Capabilities

### New Capabilities

- `hud-compositing`: how the presented frame's HUD is placed over a generated frame, with no per-game regions.
- `learned-blend`: the optional learned blend of warped frames: when it may be enabled, its cost bound and how it is trained and attributed.

### Modified Capabilities

- `game-profile`: `hold_circle` is no longer a key; `hud_tolerance` replaces `hud_threshold`.

## Impact

- Shader `crates/fg-gpu/shaders/interpolate.comp` (and the committed SPIR-V), `crates/fg-gpu/src/lib.rs`, `crates/fg-core/src/config.rs`, `crates/fg-layer/src/generate.rs`, `crates/fg-bench/src/main.rs`.
- Python reference in `reference/` and the quality tooling in `quality/` (a new HUD evaluation on triples of consecutive frames).
- `quality/golden.sha256` changes in its own commit.
- Docs: `docs/SETTINGS.md`, `ARCHITECTURE.md`, `GLOSSARY.md`, `deploy/rdr2.toml`; ADR 0025 supersedes ADR 0020.
- If the learned blend is adopted: README and `docs/PRINCIPLES.md` ("no neural network"), `THIRD_PARTY.md` and ADR 0001 for any borrowed MIT code.
