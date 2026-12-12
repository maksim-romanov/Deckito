---
name: python-refactor
description: Refactor the Python code in this repo (reference/, quality/, decky-plugin/, scripts/, tools/) in small, test-guarded steps (add annotations, os.path to pathlib, dict records to dataclasses, loops to numpy, booleans to enums). Use only when asked to refactor or clean up Python code.
disable-model-invocation: true
---

# Python refactor procedure

One change type per step, one step per commit. Never mix a refactor with a behaviour change.

## Per step

1. State the step in one line (for example "annotate `quality/crops.py`") and the files it touches.
2. Safety net first: `uv run pytest` (reference, quality, decky-plugin), and `bash quality/gate.sh` when `data/` is present. A red start means stop and report.
3. If nothing pins the behaviour, write a characterisation test first: record today's output on a fixed input and assert it (`np.testing.assert_array_equal` for exact, `assert_allclose` with a stated tolerance only when the change is a vectorisation).
4. Make the change.
5. Run `uv run ruff check . --fix`, `uv run ruff format .`, `uv run ty check`, the tests from step 2, and `bash .claude/hooks/python-ratchet.sh`.
6. Red result: revert the step, do not fix forward. Green: run `python-ratchet.sh --update` when counts dropped, and commit.

## Ask the user first (red lines)

- Numeric output of `fgref` (any change to a metric, threshold or dtype) and the `quality/gate.sh` baselines.
- The `FGTRACE3` trace format and config keys parsed by `trace2csv.py` or the Decky plugin.
- The Decky plugin's public methods called from the frontend, and `decky.pyi`.
- Anything that adds a dependency.

## Playbook

- Annotations: parameters first, then returns; `NDArray[np.float32]` for arrays; no `Any` except at an untyped library boundary, with a comment.
- `os.path` and `open()` to `pathlib.Path` (`/`, `.read_text()`, `.exists()`); one module at a time.
- Dict or tuple records to `@dataclass(frozen=True, slots=True, kw_only=True)`; the type checker finds every use.
- Boolean parameters (`FBT`) to a keyword-only argument or an `Enum`; more than 7 parameters to a dataclass.
- Per-element loops over arrays to numpy expressions; compare against the old function on random and edge inputs before deleting it.
- Long function (`C901`, `PLR0915`): extract by phase into named pure functions; I/O stays in the caller.
- Magic numbers in comparisons (`PLR2004`) to named module constants.
- Finished rule: when a count in `.lint-baseline-python` hits 0, `--update` drops its line; the rule is already enforced by `ruff.toml`.
