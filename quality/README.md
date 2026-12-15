# Quality tools

Recorded RDR2 dumps live in the ignored `data/` folder and are never published. Build `fg-bench` first (`cargo build --release -p fg-bench`).

| Tool | Purpose |
|---|---|
| `gate.sh` | t=0.5 output on one recorded pair must hash to `golden.sha256` (run after every shader change; `--update` only for a deliberate change). |
| `evaluate.py` | Halo benchmark on 20 triples with real ground truth (below). Current generator: `halo_score` 8.61. |
| `quad.py` | Ground truth for t=1/3 and 2/3 (frames Q..Q+3, game velocity chained over three steps, so pessimistic). `--extra '--vignette 1.2'` passes flags to `fg-bench`. |
| `pairs-live.json` | Frame triples from the 30 fps live recording; use with `FG_DATA=<dir with dumps>/ FG_PAIRS=quality/src/fgquality/data/pairs-live.json uv run fg-evaluate ...` (the dumps are not in git). |
| `character.py` | Edge and ghost metrics on the same t=1/3, 2/3 frames: edge raggedness, ghost energy, sharpness, flicker between the two frames. |
| `hud.py` | HUD benchmark on the same 20 triples: how well each way of placing the HUD over the generated frame matches the real presented frame, in the HUD area and outside it. `uv run fg-hud --bench target/release/fg-bench`. |
| `record_impact.py`, `frame_clock.py` | What a burst recording does to the real-frame cadence: reads `frame-clock.bin`, compares windows around each burst with placebo windows. `uv run fg-record-impact --run data/impact/<run>`; the run comes from `tools/deck/measure-record-impact.sh`. |
| `subjects.py`, `sweep_report.py` | One row per triplet of a speed sweep, with the error in the hero's outline ring and on vertical edges (poles, boards). `uv run fg-sweep-report data/sweep/<run>...`; runs come from `tools/deck/capture-speed-sweep.sh`. |
| `blend_data.py`, `blend_weights.py` | Cache of training examples of the learned blend (candidates, features, truth) and the weights file format. `uv run fg-blend-cache`; training: [training/README.md](../training/README.md). |
| `tsweep.py` | Ground-truth-free coherence check across t: hand-over to the real frames, monotonicity, jumps. Baseline in `baseline-tsweep.json`. |

```sh
uv run fg-evaluate --generator-cmd "target/release/fg-bench --previous {prev} --current {cur} --velocity {vel} --presented {pres} --depth-previous {dprev} --depth-current {dcur} --output {out} --t 0.5 --iterations 1" --name current
uv run fg-tsweep --pairs 2 --json out.json
```

# Halo benchmark for frame generators

Files: `evaluate.py` (CLI + `evaluate()` API), `domain.py`, `dumps.py`, `imaging.py`, `metrics.py`, `bench.py` (types, dump loading, array math, ground truth and metrics, fg-bench runner), `generators.py` (numpy port of
the production shaders + degraded variants), `pairs.py`/`pairs.json` (20 triples),
`crops.py` (side-by-side crops), `quad.py` (ground truth for frames at t = 1/3 and 2/3), `character.py` (edge and ghost metrics at those moments), `wires.py` (thin-line artifacts), `tsweep.py` (temporal coherence across t without ground truth). Runtime: about 15-30 s per generator for 20 pairs (8 processes).

## Usage
```
uv run fg-evaluate --builtin all                         # baseline generators: blend50, copy-cur, copy-prev
uv run fg-evaluate --generator-cmd 'bench-old --previous {prev} --current {cur} --velocity {vel} --presented {pres} \
   --depth-previous {dprev} --depth-current {dcur} --output {out} --t 0.5 --iterations 1 --radius 2' --name mine
uv run fg-evaluate --generator-py proto.py:generate --name proto   # numpy prototype
uv run fg-evaluate ... --save-dir out/ --json out.json --scenes run --vel naive
```
Several `--generator-*`/`--builtin` can be combined; the first one is the baseline for the paired table
(relative delta of `tol_band`, +-stderr, wins out of 20 frames).
Python: `from fgquality.evaluate import evaluate; evaluate(fn, dumps, pairs, name="x")` (`dumps` a `DumpDirectory`, `pairs` from `load_pairs()`), with
`fn(prev_hudless f32 HxWx3, cur_hudless, vel f32 HxWx2, depth_prev, depth_cur, presented u8 HxWx3) -> u8 HxWx3 RGB`.
Command mode gets the original dump files (hudless/depth/swapchain of P-1 and P+1) plus a temp float16 velocity file;
output = 1280x800 RGBA8 raw, t=0.5.

## Ground truth
Triple (P-1, P, P+1): generator gets prev=P-1, cur=P+1, flow P+1->P-1, depths, presented=swapchain(P+1), t=0.5;
real P (hudless) is the truth. Flow = game velocity of P+1 composed with velocity of P sampled at the matched
surface (3x3 neighbourhood, depth must agree within 10%; else 2*V). HUD pixels (swapchain != hudless) are masked.
Pairs: 3 scenes, consecutive blocks (turn 8393-98, ride 187487-92, run 210040-47), chosen where frame P sits at t~0.5
(median |V_P| / (|V_P|+|V_P+1|) in 0.42-0.58) and motion is moderate.

Bias of the ground truth, findings:
* Game velocity is accurate: warping P-1 to P with V_P leaves MAE 0.018 (run) / 0.045 (turn) overall.
* Naive 2*V proxy (the old one) is a poor total flow: warping P-1 onto P+1 leaves MAE 0.059 (run) vs 0.027 composed;
  turn 0.088 vs 0.080, ride 0.110 vs 0.081. Composed is valid on 75-99% of pixels, rest falls back to 2*V.
* BUT plain MAE is dominated by 1-3 px placement noise (frame-time jitter, non-linear motion: |V_P-V_P+1|/2 is 2.6 px
  median in run, 5 px turn, 4 px ride, plus TAA jitter). Naive 2V gets the current side exactly right and
  therefore scores ~40% lower MAE in run (0.023 vs 0.044 band) - an artefact, not better halos. Hence the shift-tolerant metric.
* Oracle ceiling (exact V_P backward + splatted V_P+1 forward): band MAE 0.018 (run), 0.045 (ride), 0.038 (turn).
* Capture motion is 2-4x normal play and skipping a frame doubles it again (run median |Vc| ~23 px, turn ~226 px,
  turn is a stress case). Absolute numbers are therefore pessimistic; use them for ranking, not as "what the player sees".
* Fallbacks (consistency/occlusion -> current) are proxy-sensitive: composed says `cons-off`/`flow-only` are as good or
  better than baseline, naive says clearly worse. Do not conclude about fallback thresholds from this benchmark alone.

## Metrics (all computed inside the "band" = 16 px dilation of depth-edges (relative jump >12%) and velocity edges of real P)
* `tol_band`: mean of shift-tolerant error (min over +-2 px shifts), both directions. `invented` = generated content absent
  from the real frame (ghost / wrong background), `lost` = real content missing.
* `halo_score` = 100 * fraction of band pixels still wrong by >0.06 after the tolerance (headline, lower is better).
* `ghost` = excess gradient energy vs real P (edge duplication), `smear` = lost gradient energy. `band_mae`, `mae` = raw L1.
* `flicker` = mean |E_{k+1}-E_k| of the signed error over consecutive generated frames (temporal instability).
* `band_frac`: band covers 39% (run), 59% (turn), 91% (ride: foliage everywhere) of valid pixels.

## Baseline (bench-old, radius 2, composed flow)
| scene | halo_score | tol_band | invented | lost | ghost | smear | flicker | band_mae | mae |
|---|---|---|---|---|---|---|---|---|---|
| turn | 18.64 | 0.0326 | 0.0336 | 0.0316 | 0.151 | 0.100 | 0.105 | 0.0663 | 0.0476 |
| ride | 14.60 | 0.0245 | 0.0237 | 0.0253 | 0.063 | 0.061 | 0.107 | 0.0714 | 0.0732 |
| run | 4.99 | 0.0111 | 0.0110 | 0.0113 | 0.021 | 0.022 | 0.066 | 0.0414 | 0.0370 |
| overall | 11.97 | 0.0216 | 0.0216 | 0.0216 | 0.073 | 0.057 | 0.092 | 0.0579 | 0.0511 |

## Validation: do numbers rank candidates like crops do?
Overall `tol_band` / `halo_score` (composed flow), paired change vs bench-r2 and wins in 20 frames:
The shader variants in the table below (np-port, r0/r2/r6, warp-*-only, flow-only, cons-*, occ-*) came from a numpy port of an earlier shader design that was removed from `fgquality`; evaluate the current shaders with `--generator-cmd` and fg-bench.
| generator | tol_band | halo_score | vs baseline | notes |
|---|---|---|---|---|
| bench-r2 = np-port | 0.0216 | 11.97 | - | GPU shader and numpy port agree (mean diff 0.07/255) |
| bench-r0 | 0.0223 | 12.54 | +3.1% +-0.8%, better in 1/20 | crops: bigger cut-outs at arm/legs |
| bench-r6 | 0.0214 | 11.93 | -0.9% +-1.0%, 9/20 | not resolvable; ghost-edge metric 0.062 vs 0.073 hints cleaner |
| blend50 | 0.0434 | 29.5 | +101% | doubled arms everywhere in crops |
| copy-cur | 0.0542 | 32.1 | +151% | crisp but wrong pose; copy-prev similar |
| warp-prev-only | 0.0265 | 14.5 | +23% | torn fragments in crops |
| flow-only / cons-off | 0.0200 / 0.0201 | 11.9 / 11.2 | -7% | fallbacks do not help under this truth |
Raw MAE ranks the same coarse classes but spans only 1.5x (blend50 0.085 vs baseline 0.058 band MAE); the tolerant
metric spans 2x and separates radius 0 from 2 (raw band MAE: 0.0604 vs 0.0579, +4%, similar).
Crops: `work/crop_run_char.png` (frame 210046, character) and `work/crop_run_pole.png` (210044, pole/railing).

## Shader check on a CPU Vulkan driver
`quality/lavapipe/run.sh [DUMP_DIR [FRAME ...]]` builds `fg-bench` in an Alpine container, runs the real shaders on lavapipe
and compares each frame with the local GPU using the `gpu_match` criteria (`fgref.lavapipe_match`). Needs Docker, the
recorded dumps inside the repository and a local Vulkan GPU; the first run downloads the image and crates.

## Caveats
* Resolution: roughly 3% relative differences are detectable with 20 pairs; sub-1% (r2 vs r6) are not.
* Single flow input per generator; a generator that wants forward flow or two-sided flow gets only the composed one.
* Pure-halo thin structures (poles) are mostly hidden by the +-2 px tolerance if misplaced by <=2 px; use crops for those.
* turn scene has huge motion (composed median 226 px); weight it less.
