# Tasks

## 1. Evaluation harness on triples

- [x] 1.1 Port the scratch harness into `quality/src/fgquality/` as a ruff-clean tool: triples of consecutive frames, doubled velocity, pure generated scene via a presented frame made from the colour without HUD, HUD and outside-HUD PSNR and MAE. Verify `uv run ruff check .`, `uv run ty check` and `uv run pytest` pass.
- [x] 1.2 Add a unit test with a synthetic translucent disc over a gradient that checks the HUD mask and the metrics. Verify the test passes.
- [x] 1.3 Run the tool on the 20 packaged triplets with the unchanged `fg-bench` and update the table in `design.md` (D1, D2) with its numbers. Verify the `bench` variant equals the `threshold` variant (the emulation matches the shader).
- [x] 1.4 Document the command in `quality/README.md` (the place for benchmarks; `docs/DEVELOPMENT.md` already points there). Verify `python3 scripts/check_docs.py` passes.

## 2. HUD compositing in the reference

- [x] 2.1 Implement the transparency estimate, the mask and the capped composition in the Python reference module that mirrors `interpolate.comp` (`reference/src/fgref/`). Verify with a test that at t = 1 the HUD area equals the presented frame within one 8-bit step.
- [x] 2.2 Test that pixels differing by at most `hud_tolerance` keep the generated scene, and that a deviation above 0.10 per channel under a translucent element is capped. Verify `uv run pytest reference` passes.

## 3. HUD compositing on the GPU

- [x] 3.1 In `crates/fg-gpu/shaders/interpolate.comp` remove `circleWeight`, `holdCircles` and the binary `hudThreshold` test; add the transparency estimate and composition; replace the two push-constant members with `float hudTolerance`. Run `crates/fg-gpu/shaders/build.sh` and commit the SPIR-V. Verify `cargo test -p fg-gpu` and the comparison against the reference pass.
- [x] 3.2 In `crates/fg-gpu/src/lib.rs` remove `MAX_HOLD_CIRCLES` and `hold_circles`, rename `hud_threshold` to `hud_tolerance` (default 0.03), and update the push-constant mirror struct. Verify `cargo clippy --workspace --all-targets --locked -- -D warnings` is clean.
- [x] 3.3 In `crates/fg-bench/src/main.rs` remove `--hold-circles`, add `--hud-tolerance`. Verify the bench runs on the gate pair at t = 0.5 and t = 1.

## 4. Profile and layer

- [x] 4.1 In `crates/fg-core/src/config.rs` remove `hold_circle`, replace `hud_threshold` with `hud_tolerance` (finite, at least 0, default 0.03). Add tests for the default, a negative value, and the removed `hold_circle` key being rejected. Verify `cargo test -p fg-core` passes.
- [x] 4.2 In `crates/fg-layer/src/generate.rs` stop passing circles and pass `hud_tolerance`. Verify `cargo test --workspace` passes.
- [x] 4.3 Update `deploy/rdr2.toml`, `docs/SETTINGS.md`, `docs/ARCHITECTURE.md` (generation step 3 and the HUD paragraph), `docs/GLOSSARY.md` (drop "hold circle"). Verify `python3 scripts/check_docs.py` passes.
- [x] 4.4 Add ADR 0025 "compose HUD with estimated transparency" as a new file in `docs/decisions/`, mark ADR 0020 `Superseded by 0025`, update `docs/decisions/README.md`. Verify `python3 scripts/check_docs.py` passes.

## 5. HUD verification and golden hash

- [x] 5.1 Run the harness (1.1) on the GPU output: HUD PSNR not below the one-frame result minus 0.3 dB, outside-HUD PSNR unchanged, at most 1 of 20 triples worse than now. Verify by the printed table and crops of `live30:6328` and `trail-02:14016`.
- [x] 5.2 Update `quality/golden.sha256` with `bash quality/gate.sh --update` in its own commit, with the reason in the message. Verify `bash quality/gate.sh` passes.
- [ ] 5.3 Time the generator on the Deck with timestamp queries before and after; record in `docs/PERFORMANCE.md`. Verify the increase is at most 0.1 ms per generated frame.
- [ ] 5.4 Play RDR2 on the Deck at x3 with minimap, health rings and prompts visible and `generated_marker` off. Verify there is no seam at the HUD borders and no scene wedge through the minimap in a fast turn.

## 6. Learned blend (gated)

- [ ] 6.1 Measure the 3x3 convolution shader (from Syluxium shader `flow_fuse_conv`, MIT notice kept) on the Deck in `fg-bench` with random weights at 1/4 and 1/8 resolution and 8, 16, 32 channels, fp32 and fp16. Record the table in `docs/PERFORMANCE.md`. Verify the table exists with the measured ms per pass.
- [ ] 6.2 Decide with the table: if no configuration fits the 0.5 ms bound of the `learned-blend` spec, record the result in ROADMAP "Tried and dropped", remove 6.3-6.6 from this file and stop; otherwise write the chosen architecture into `design.md` D4. Verify the decision is written in one of the two places.
- [ ] 6.3 Add a training tool in `tools/` that builds training pairs from recorded triples, trains the chosen network, holds out whole clips, and exports weights as a committed array. Verify `uv run pytest` covers the export format and a smoke training run finishes.
- [ ] 6.4 Add the blend pass and the profile key (off by default), weights loaded once at layer start. Verify with the gate that the default output keeps the golden hash and with a test that no allocation happens on the render thread.
- [ ] 6.5 Evaluate on held-out clips with the harness and the quality benchmark: not worse in any category. Verify the result is recorded in `docs/PERFORMANCE.md`.
- [ ] 6.6 If adopted, update README and `docs/PRINCIPLES.md` ("no neural network"), add `THIRD_PARTY.md` entries, re-read ADR 0001 and add a decision file. Verify `python3 scripts/check_docs.py` passes.

## 7. Other candidates

- [x] 7.1 Per-pixel vector choice by two-sided agreement at holes: implement in the reference, measure with the harness against ROADMAP item 5. Adopt on a gain with no category worse, otherwise record in ROADMAP "Tried and dropped". Verify the measurement is recorded either way.
- [x] 7.2 3x3 vector median on the flow: same procedure.
- [x] 7.3 Brightness-robust matching cost in the depth-mismatch rejection (ADR 0019): same procedure.
- [ ] 7.4 Synthetic ground-truth scenes as a gate without local dumps (Ghostframe idea; write our own scenes): add to `quality/`, wire into CI. Verify the CI job runs and fails on a deliberately broken shader.

## 8. Integration

- [x] 8.1 Run `cargo fmt --all`, `cargo clippy --workspace --all-targets --locked -- -D warnings`, `cargo test --workspace`, `bash quality/gate.sh`, `bash .claude/hooks/lint-ratchet.sh`, `uv run ruff check .`, `uv run pytest`, `python3 scripts/check_docs.py`. Verify all pass.
- [ ] 8.2 Run `openspec validate improve-generator-quality`. Verify it reports the change valid.

## Workflow follow-up

- Archive the change after review and the Deck check in 5.4.
