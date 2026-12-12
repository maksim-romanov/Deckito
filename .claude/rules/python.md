---
paths:
  - "**/*.py"
---

# Python

- Python 3.12 syntax: `X | None`, `list[int]`, `type` aliases, `match` for dispatch on shape. No `typing.List/Optional`.
- Every function signature is fully annotated, including `-> None`. Arrays: `numpy.typing.NDArray[np.float32]`, state dtype and layout in the name or docstring-free comment only when not obvious.
- Data is `@dataclass(frozen=True, slots=True, kw_only=True)`; a fixed set of choices is an `Enum` or `Literal`, never a string or a boolean pair. No bare `dict` records passed between functions.
- Declarative over imperative: comprehensions, `sum`/`any`/`all`, `itertools`, numpy vectorisation. No per-pixel or per-row Python loops over arrays.
- Pure functions in the middle, I/O (files, subprocess, env, `print`) at the edges (`main`, scripts). `print` only under `scripts/`, `tools/`, `quality/`.
- `pathlib.Path`, never `os.path`; `with` for every resource; `subprocess.run(..., check=True)` with a list argv.
- Full-word names (`frame`, `motion_vectors`, `parser`), not `img`, `arr`, `mv`, `fn`, `ap`, `p`, `m`. Only these stay short: loop indices `i j k n`, image coordinates `x y t dx dy xs ys x0 y0 w h`, and `_`. Constants are module-level `UPPER_CASE`; no magic numbers in comparisons.
- Files: `snake_case.py` (importable, no hyphens), stubs `.pyi`; a file has the executable bit exactly when it has a shebang. Test files `test_*.py`.
- Python is the cold zone (`docs/CODE_STYLE.md`, part C): readability wins; no micro-optimisation. Vocabulary from `docs/GLOSSARY.md` (`triplet`, `real frame`, `generated frame`).
- Every module starts with a docstring (purpose, and what it does not do); public functions state their contract (errors, units) once they need more than their name. A function has at most 7 parameters: beyond that, a frozen keyword-only dataclass. Booleans are keyword-only and passed by keyword.
- Exceptions: raise a specific type with the message in a variable or a custom class; never `except Exception` without re-raise.
- `# noqa` / `# type: ignore` only with a rule code and a reason; never to silence a rule that the fix would satisfy.
- Checks: `uv run ruff check .`, `uv run ruff format .`, `uv run ty check`, `uv run pytest`, `bash .claude/hooks/python-ratchet.sh` (counts may only go down). Modules import each other as `from fgquality import metrics`; no `sys.path` edits.
