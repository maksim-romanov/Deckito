# Deckito: Vulkan frame-generation layer (Rust, unsafe FFI)

Implicit Vulkan layer loaded into a game process. Hot path = the game's render thread: never block it, never allocate on it. Principles every change must follow: `docs/PRINCIPLES.md`; code style and readability rules: `docs/CODE_STYLE.md`; use the terms of `docs/GLOSSARY.md`. Architecture and decisions: `docs/ARCHITECTURE.md`, `docs/DECISIONS.md`, config keys: `docs/SETTINGS.md`.

## Commands

- Format: `cargo fmt --all`
- Lint (CI, must stay at 0 warnings): `cargo clippy --workspace --all-targets --locked -- -D warnings`
- Test: `cargo test --workspace`
- Regression gate (needs local dumps in `data/`): `bash quality/gate.sh`
- Lint ratchet: `bash .claude/hooks/lint-ratchet.sh` (counts in `.lint-baseline` may only go down; `--update` after a fix)
- Python (uv workspace; ruff `ALL`, ty): `uv sync`, `uv run ruff format .`, `uv run ruff check .`, `uv run ty check`, `uv run pytest`
- Python ratchet: `bash .claude/hooks/python-ratchet.sh` (ruff and ty counts in `.lint-baseline-python` may only go down; `--update` after a fix). Style: `.claude/rules/python.md`
- TypeScript (per package `decky-plugin/`, `site/`; pnpm, Biome, vitest): `pnpm verify` (plugin) or `pnpm verify:all` (site) = lint, types, spell, knip, tests, build. Rules: `.claude/rules/typescript.md`, `frontend-architecture.md`
- Release build for the Deck: `cargo zigbuild --release --locked --target x86_64-unknown-linux-gnu.2.31 -p fg-layer`

## Hard rules

- English only in code, comments, docs, commits. Commit messages: short, human, no AI attribution.
- Names are full words (`device`, not `dev`); no abbreviations except Vulkan spec names.
- No narrative comments: comment only a hidden constraint, an invariant, or surprising behaviour. Every `unsafe` block has a `// SAFETY:` comment naming the invariant.
- No `unwrap()` outside tests; `expect("...")` only for a violated invariant. Never panic across an `extern "system"` entry point.
- `#[expect(lint, reason = "...")]`, never bare `#[allow]`.
- Booleans that travel together become an enum or a struct; a function with more than 7 parameters takes a struct.
- Delete dead code and unused imports in the same change. No compatibility stubs.
- New global state needs a reason; prefer a context struct passed in. Statics only at the C entry points.

## Gotchas

- `QUEUE_LOCK` serialises the game's queue use, acquire and present while presentation is on; the present hook holds it through copy, plan, generate and blit, so keep that work short.
- Timing series are sampled one call in sixteen; do not add per-call atomics to hooks.
- A refactor must not change recorded output: run the tests and the gate before and after.
