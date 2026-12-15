# Benchmarks

A decision rests on three checks: the real frames between two captured ones (ground truth), how a player sees the result ([PERCEPTION.md](PERCEPTION.md)), and what it costs on the Deck. A metric selects candidates and never replaces viewing; the final number comes from the Deck ([PRINCIPLES.md](PRINCIPLES.md), section 3). Tools and usage: [quality/README.md](../quality/README.md).

## Axes

| Axis | Tools today | Gap |
|---|---|---|
| Frame quality | `fg-evaluate`, `fg-hud`, `fg-quad`, `fg-character`, `fg-wires`, `fg-tsweep`, `quality/gate.sh` | 3 scenes of one game; no metric for real and generated frames alternating at 30 Hz |
| Rhythm and latency | `tools/deck/measure-flips.sh` (mean flips per second), `tools/deck/measure-rates.sh` | no stored trace with interval percentiles and lost frames; no latency method |
| Cost | timestamp queries and hook timing ([BUDGETS.md](BUDGETS.md)), `conv_cost` for a convolution pass ([PERFORMANCE.md](PERFORMANCE.md)) | power, heat and a long run not measured |
| Stability | the `present stuck` line in the log | no recorded long session |
| Compatibility | RDR2 on one SteamOS | no matrix, no LCD |

## Ground truth

- Triplets: three consecutive real frames from a 30 fps recording; the middle one is the reference for a frame generated from the outer two. 20 triplets from 3 scenes are in use. The capture moves 2-4 times faster than play, and the reference measures closeness to the real frame, not perceived quality (a generator that does not copy anti-aliasing jitter is penalised). Use it to rank candidates, not as what the player sees.
- The composed velocity (flow of the next frame plus the flow of the middle frame) scores worse than the constant-velocity flow 2 x V on fast objects, because it falls back where the middle frame does not see the surface; at run time the layer has only the constant-velocity flow. Learned-blend training and the sweep metrics use 2 x V.
- Synthetic scenes with known motion: planned, as a separate check that runs without recordings.

## Rules

1. Target: tune on development pairs and read held-out pairs only when a decision is made. Today there is one set of pairs and no split.
2. Count scenes, not frames: 20 triplets from 3 scenes are 3 observations. Report each scene on its own.
3. Write the decision rule before the run: the effect size that counts, and which scenes must not get worse.
4. One headline metric per axis plus guards; no combined score.
5. Deck runs: at least 5 runs of 60 s or more after a warm-up of 2-3 minutes, the same power mode and brightness, on the charger. Alternate baseline and candidate (A B A B). First repeat the baseline alone: its spread is the noise floor, and a change smaller than that is not a result. Record clocks and temperature.
6. Run each game at 30, 40 and 45 real fps.
7. Every result records the commit, the profile, SteamOS, Proton, the driver and the game build.
8. Deck numbers and development-machine numbers are never mixed. Recordings are never published.

The "do no harm" run compares the game's own frame times on one scene: without the layer, with the layer and no generation, with generation. Not recorded yet.

## Recorder impact

Does a burst recording slow the game's real frames? One launch of the game, standing still with the camera panned slowly by `tools/deck/inputd.py`.

```sh
tools/deck/measure-record-impact.sh <run> 7 generation capture-only
uv run fg-record-impact --run data/impact/<run>
```

| Part | What it does |
|---|---|
| Conditions | `generation` (profile `mode = present`) and `capture-only` (`mode = off`); the profile is switched live and restored at the end |
| Events | per condition, a real 4-frame burst alternates with a placebo event of the same shape and no recording; at most 14 bursts per launch (1 GiB dump budget) |
| Windows | in frame indices from `frame-clock.bin`: 120 frames before, 90 of lead, the burst, 120 of drain; each compared with the 120 frames before the lead |
| Result | per condition and phase: median, p99 and share of frames over 50 ms, as a difference with a 95 % bootstrap interval, next to the placebo; "separated" means the recording interval lies wholly above the placebo one |
| Also saved | `system.jsonl` (1 Hz GPU, memory, disk, thermal and thread counters from `tools/deck/sample_system.py`), `layer.log`, `counters.log`, the profile and a manifest |

Needs `telemetry = true` and `logging = full`. A condition with fewer than 3 events has no interval. The first 5400 frames are warm-up and are not measured. Not covered: a second launch with `DECKFG_OUT=/dev/shm` and one with `DECKFG_RECORD_SLOTS=4`; those change launch options, so they are separate runs.

## A game's benchmark pack

- a manifest of clips and a command that fetches them;
- a pairs file of triplets, split into development and held-out;
- scenes by motion: slow pan, fast turn, character motion, vegetation, occlusion, particles, fine textures, scene cut, HUD change;
- a note on what the game draws: camera, vegetation, particles, transparency, motion blur, HUD, lighting changes.

## From idea to decision

1. Read "Tried and dropped" in [ROADMAP.md](ROADMAP.md).
2. Propose an OpenSpec change: the hypothesis, the axis, the budget in milliseconds on the Deck.
3. Compare baseline and candidate on the same pairs, one variable changed: `uv run fg-evaluate`.
4. Adopt (a decision file; a deliberate output change updates `quality/golden.sha256` in its own commit) or drop (a row in "Tried and dropped").
5. Confirm on the Deck.

A learned model or a prediction of the next frame is adopted only if its cost fits the Deck budget, its gain shows on held-out pairs, a bad prediction falls back to the real frame, and it stays off by default until then.
