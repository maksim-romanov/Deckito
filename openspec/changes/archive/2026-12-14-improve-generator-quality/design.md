# Design

## Context

`interpolate.comp` ends with a hard switch: where `max|presented - colour without HUD| > hud_threshold` (0.05) the pixel is the real frame, elsewhere the generated one; `hold_circle` circles force the real frame. The colour without HUD is copied before the game applies sharpening and similar effects, so the difference map also lights up on scene edges (0.01-0.05), and a translucent HUD (the minimap) gives a patchy mask. See `proposal.md` for the motivation.

Constraints: the render thread never blocks or allocates; one Deck, one game; no extra previous-presented-frame copy; the GPU output must match the Python reference (ADR 0009); SPIR-V is committed.

## Goals / Non-Goals

**Goals:**
- Replace the threshold and the circles with one per-pixel composition that needs no regions.
- Put a measured gate (triples of consecutive real frames) in front of every quality change in this branch, including the learned blend.

**Non-Goals:**
- Moving or animated HUD: it is taken from the current frame, as now.
- Games other than RDR2.
- Reading the HUD from the game's own HUD pass (not available through the buffers we find).

## Decisions

### D1. Transparency from one presented frame

With presented `P = (1 - a) * S + A`, scene `S` (colour without HUD) and HUD contribution `A` in [0, a], the smallest `a` consistent with a colour in [0, 1] is, per channel, the larger of `1 - P/S` and `(P - S)/(1 - S)`; take the maximum over channels. Noise is removed first by soft-thresholding `P - S` by `hud_tolerance`. The frame is then `mix(G, P + (1 - a) * (G - S), m)`, with `G` the generated scene and `m` a smoothstep of `a` (0.03 to 0.13).

Measured by `fg-hud` on the 20 packaged triplets (frames P-1, P, P+1 of scenes `turn`, `ride`, `run`; the generator gets P-1 and P+1 with the composed velocity and makes the middle; the truth is the presented frame of P; PSNR in the HUD area, 4-6% of the frame):

| Variant | HUD PSNR, dB | HUD error x255 | wins / losses vs threshold |
|---|---|---|---|
| scene only, no HUD handling | 13.74 | 43.50 | 0 / 20 |
| real presented frame P+1 | 18.18 | 20.48 | 0 / 19 |
| threshold (now; the `bench` output is identical) | 19.84 | 16.99 | - |
| transparency from one frame | 20.53 | 14.86 | 20 / 0 |
| transparency from one frame, deviation capped at 0.10 | 20.57 | 14.73 | 20 / 0 |

Outside the HUD every variant is 21.98 dB. An earlier scratch run on 20 other triples (doubled velocity instead of the composed one, five dump sets) gave the same order with larger margins: threshold 20.44, `hold_circle` 20.48, soft dilated mask 20.23, additive residual 20.49, one-frame transparency 21.69, two-frame transparency 21.64. Alternatives rejected: `hold_circle` (no gain, needs coordinates), soft mask (worse), two-frame transparency (no gain and needs a copy of the previous presented frame), additive residual (no gain).

The estimate is a lower bound, so an opaque saturated colour over a mid-tone scene of a similar colour (red 0.9 over 0.7) cannot be told from a translucent white one; a coverage above 0.75 is snapped towards 1 to make most opaque elements exact, and the rest is bounded by D2.

### D2. Cap the deviation under the HUD

Transparency from one frame lets the generator's own errors show through a translucent element (in the scratch run a wrong brown wedge through the minimap in a fast camera turn, 2 of 20 triples worse by 1-2 dB). Capping `G - S` at 0.10 per channel halved that worst case in the scratch run; on the packaged triplets, whose composed velocity is better, the cap costs nothing (20.57 vs 20.53 dB). The cap is a constant in the shader, not a setting.

### D3. Evaluation harness lives in `quality/`

`fg-hud` (`quality/src/fgquality/hud.py`) reuses the existing triplets, the composed velocity and `BenchRunner`. The pure generated scene comes from `fg-bench` with the colour without HUD passed as the presented frame, so every variant starts from the same scene; the earlier behaviour is emulated in numpy and checked against the bench output. Every later task in this branch reports against it. Known limit: PSNR does not see seams, so crops are inspected too.

### D4. Learned blend: measure cost first

Syluxium Motion (MIT) has a 48 000-weight network of 3x3 convolutions at quarter resolution that outputs a softmax over (warp A, warp B, generated) plus a small correction. Its weights were trained on their motion output and do not transfer to our scatter-based frames. Its cost on a 7700 XT is 1.5-2 ms; scaled to the Deck this is several ms by estimate, far above the 0.5 ms bound in the spec. ROADMAP lists "optical flow from the picture, learned correction" as tried and dropped because training did not generalise.

Order of work: (1) measure the convolution shader on the Deck with random weights at several sizes and channel counts in `fg-bench`; (2) pick the smallest architecture that fits 0.5 ms: a per-pixel network of a few hundred weights on features the shader already computes (depth mismatch, flow disagreement, hole kind, warp error), or a shrunk convolution (1/8 resolution, 8-16 channels, fp16, only on flagged pixels); (3) train on our recordings with held-out clips; (4) adopt only through the spec's gates. If step 1 or 3 fails the gate, the result goes to ROADMAP "Tried and dropped" and the requirement set stays as the contract for a later attempt.

Alternatives: use the Syluxium weights as they are (rejected: wrong input distribution); a network that generates the frame (rejected: cost, and ADR 0015).

### D5. Other candidates, each behind the harness

| Candidate | Source | Targets |
|---|---|---|
| Per-pixel vector choice by two-sided agreement | Ghostframe `compose.wgsl`, Syluxium refine | ROADMAP item 5, seams along filled areas |
| 3x3 vector median on the flow | Syluxium shader `flow_smooth` (in its `shaders/` folder) | same; averaging flow variants gave about 1% before |
| Brightness-robust matching cost | Syluxium `cost()` | ADR 0019 depth-mismatch rejection |
| Synthetic scenes with exact ground truth | Ghostframe module `scene` (in its `src/` folder) | a quality gate that needs no local dumps |

A candidate is adopted only if the harness shows a gain with no category worse; otherwise it is recorded in ROADMAP "Tried and dropped".

## Risks / Trade-offs

- [Transparency is a lower bound, so a HUD colour close to the scene gets too small a value] → the error is bounded by `(1 - a) * (G - S)` and capped by D2; checked on 20 triples.
- [Game post-processing above `hud_tolerance` marks scene pixels as HUD] → tolerance is a profile key; the harness reports the outside-HUD error and it stayed equal to the baseline.
- [Generator errors show through translucent HUD] → D2 cap, one loss of 20 triples.
- [Removing `hold_circle` breaks existing profiles] → strict parsing rejects the key loudly; `deploy/rdr2.toml` is updated; one shipped profile.
- [The convolution network does not fit the budget or does not generalise] → gated by spec; cost measured before any training.
- [Borrowed code] → MIT notice kept, `THIRD_PARTY.md`, ADR 0001 re-read.

## Migration Plan

Single branch `feat/generator-quality`. The golden hash changes in its own commit with the reason. The learned blend and the other candidates land as separate commits behind their own gates and can be dropped without touching the HUD work. Rollback: revert the branch; profiles with `hold_circle` work again.

## Measured candidates (reference mirror, 20 pairs, `fg-evaluate`, tol_band relative to the current generator)

| Candidate | tol_band | Wins |
|---|---|---|
| 3x3 vector median | +0.4% | 3/20 |
| per-pixel vector choice by two-sided agreement | -0.6% | 18/20 |
| brightness-robust matching cost (local gain 1/1.5..1.5) | -2.0% | 20/20 |

The median is dropped. The brightness-robust cost without the 3x3 box gives the same -2.0% (19/20) and is adopted in the shader (decision 0026; GPU output 0.0154 against 0.0157). Vector choice by agreement costs 18 extra taps per pixel for -0.6% and is not adopted.
