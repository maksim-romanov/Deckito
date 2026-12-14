# Design

Decisions carried over from `improve-generator-quality` (archived).

### D1. Learned blend: measure cost first

Syluxium Motion (MIT) has a 48 000-weight network of 3x3 convolutions at quarter resolution that outputs a softmax over (warp A, warp B, generated) plus a small correction. Its weights were trained on their motion output and do not transfer to our scatter-based frames. Its cost on a 7700 XT is 1.5-2 ms; scaled to the Deck this is several ms by estimate, far above the 0.5 ms bound in the spec. ROADMAP lists "optical flow from the picture, learned correction" as tried and dropped because training did not generalise.

Order of work: (1) measure the convolution shader on the Deck with random weights at several sizes and channel counts in `fg-bench`; (2) pick the smallest architecture that fits 0.5 ms: a per-pixel network of a few hundred weights on features the shader already computes (depth mismatch, flow disagreement, hole kind, warp error), or a shrunk convolution (1/8 resolution, 8-16 channels, fp16, only on flagged pixels); (3) train on our recordings with held-out clips; (4) adopt only through the spec's gates. If step 1 or 3 fails the gate, the result goes to ROADMAP "Tried and dropped" and the requirement set stays as the contract for a later attempt.

Alternatives: use the Syluxium weights as they are (rejected: wrong input distribution); a network that generates the frame (rejected: cost, and ADR 0015).

The gate on triples is `fg-hud` in `quality/` (see `quality/README.md`).
