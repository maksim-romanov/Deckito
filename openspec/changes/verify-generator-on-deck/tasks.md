# Tasks

## 1. Verify the HUD composition on the Deck

- [ ] 1.1 Time the generator on the Deck with timestamp queries before and after; record in `docs/PERFORMANCE.md`. Verify the increase is at most 0.1 ms per generated frame.
- [ ] 1.2 Play RDR2 on the Deck at x3 with minimap, health rings and prompts visible and `generated_marker` off. Verify there is no seam at the HUD borders and no scene wedge through the minimap in a fast turn.

## 2. Learned blend (gated)

- [ ] 2.1 Measure the 3x3 convolution shader (from Syluxium shader `flow_fuse_conv`, MIT notice kept) on the Deck in `fg-bench` with random weights at 1/4 and 1/8 resolution and 8, 16, 32 channels, fp32 and fp16. Record the table in `docs/PERFORMANCE.md`. Verify the table exists with the measured ms per pass.
- [ ] 2.2 Decide with the table: if no configuration fits the 0.5 ms bound of the `learned-blend` spec, record the result in ROADMAP "Tried and dropped", remove 6.3-6.6 from this file and stop; otherwise write the chosen architecture into `design.md` D1. Verify the decision is written in one of the two places.
- [ ] 2.3 Add a training tool in `tools/` that builds training pairs from recorded triples, trains the chosen network, holds out whole clips, and exports weights as a committed array. Verify `uv run pytest` covers the export format and a smoke training run finishes.
- [ ] 2.4 Add the blend pass and the profile key (off by default), weights loaded once at layer start. Verify with the gate that the default output keeps the golden hash and with a test that no allocation happens on the render thread.
- [ ] 2.5 Evaluate on held-out clips with the harness and the quality benchmark: not worse in any category. Verify the result is recorded in `docs/PERFORMANCE.md`.
- [ ] 2.6 If adopted, update README and `docs/PRINCIPLES.md` ("no neural network"), add `THIRD_PARTY.md` entries, re-read ADR 0001 and add a decision file. Verify `python3 scripts/check_docs.py` passes.

## 3. Validation

- [x] 3.1 Run `openspec validate verify-generator-on-deck`. Verify it reports the change valid.
