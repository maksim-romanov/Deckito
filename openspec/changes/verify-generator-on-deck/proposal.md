# Proposal

## Why

`improve-generator-quality` is implemented and verified on recorded triples, but the checks that need a Steam Deck are not done: the generator's cost with the new HUD composition, a play-through with the HUD visible, and the cost of the optional learned blend. They are split out so the finished work can be archived.

## What Changes

- Time the generator on the Deck and play RDR2 at x3 to confirm the HUD composition has no seams.
- Measure the learned blend's convolution on the Deck. If no size fits the bound in `learned-blend`, record the result in ROADMAP "Tried and dropped" and stop; otherwise train, add the pass behind a profile key and evaluate on held-out clips.

## Capabilities

### New Capabilities

- `learned-blend`: the optional learned blend of warped frames: when it may be enabled, its cost bound and how it is trained and attributed.

## Impact

- `docs/PERFORMANCE.md` gets the timing and convolution tables.
- If the blend is adopted: the shader and profile key, a training tool in `tools/`, README and `docs/PRINCIPLES.md` ("no neural network"), `THIRD_PARTY.md`, and a decision file.
