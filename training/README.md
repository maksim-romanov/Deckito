# training

Trains the learned blend network on cached examples of one game. Not part of the default environment (needs PyTorch): `uv sync --all-packages`, then `uv run --package fgtrain ...`.

```sh
uv run fg-blend-cache                                            # builds data/blend/stride8/*.npz from data/sweep runs (fg-bench with debug layers)
uv run --package fgtrain fg-train-blend --output data/blend/weights/rdr2.bin [--final]
uv run --package fgtrain fg-eval-blend --weights data/blend/weights/rdr2.bin --runs validation
uv run --package fgtrain fg-parity-blend --weights data/blend/weights/rdr2.bin   # GPU blend against PyTorch (needs the release fg-bench)
uv run --package fgtrain pytest training/tests
```

| Part | Where |
|---|---|
| Examples, split, mirror augmentation, weights file format | `quality/src/fgquality/blend_data.py`, `blend_weights.py` |
| Network (3 convolutions, 16 channels, 1/8 resolution, softmax over previous, current, generated) | `training/src/fgtrain/network.py` |
| Loss: L1 + worst 10% + hole pixels + Laplacian pyramid | `training/src/fgtrain/losses.py` |
| Scores against the generator with the benchmark metrics | `training/src/fgtrain/evaluate.py` |

Runs are never split: train `run1 sweep2 sweep3`, validation `dawn1 sweep5` (picks the best epoch), test `run2 gallop1` (read once with `--final`). Every burst of four real frames gives four examples: two at t = 1/2 (flow 2 x V), one each at t = 1/3 and 2/3 (flow 3 x V); t is the 19th network input. The flow is the constant-velocity flow, which is what the layer has at run time. Use the weights in the layer with `learned_blend = "<file>"` ([SETTINGS.md](../docs/SETTINGS.md)). Flips negate the flow along the mirrored axis; temporal reversal is not used (the flow of the other frame is not available). Results: [PERFORMANCE.md](../docs/PERFORMANCE.md).
