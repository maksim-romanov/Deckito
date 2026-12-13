# Deckito: Vulkan frame-generation layer (Rust, unsafe FFI)

Implicit Vulkan layer loaded into a game process. Hot path = the game's render thread: never block it, never allocate on it.

## Start here

| Task | Read | Run |
|---|---|---|
| A new feature or a behaviour change | `openspec/` (propose a change before coding; needs the `openspec` CLI, see `CONTRIBUTING.md`) | `openspec validate <change>` |
| Any change | `docs/PRINCIPLES.md`, `docs/CODE_STYLE.md`, `docs/GLOSSARY.md` | the checks below |
| Layer or presenting | `docs/ARCHITECTURE.md` (code map), `crates/fg-layer/AGENTS.md`, `.claude/rules/rust-unsafe-ffi.md` | `cargo test --workspace`, `bash quality/gate.sh` |
| Shader or generator output | `crates/fg-gpu/AGENTS.md`, `docs/decisions/` | `bash quality/gate.sh` |
| A setting or profile key | `docs/SETTINGS.md`, `crates/fg-core/src/config.rs` | `cargo test -p fg-core` |
| Python tools | `.claude/rules/python.md` | `uv run ruff check .`, `uv run pytest` |
| `decky-plugin/`, `site/` | `.claude/rules/typescript.md`, `frontend-architecture.md` | `pnpm verify` or `pnpm verify:all` |
| Docs or comments | `.claude/rules/comments.md`, `.claude/rules/documentation.md` | `python3 scripts/check_docs.py` |

## Commands

- Format: `cargo fmt --all`
- Lint (CI, must stay at 0 warnings): `cargo clippy --workspace --all-targets --locked -- -D warnings`
- Test: `cargo test --workspace`
- Regression gate (needs local dumps in `data/`): `bash quality/gate.sh`
- Docs check: `python3 scripts/check_docs.py`
- Lint ratchet: `bash .claude/hooks/lint-ratchet.sh` (counts in `.lint-baseline` may only go down; `--update` after a fix)
- Python (uv workspace; ruff `ALL`, ty): `uv sync`, `uv run ruff format .`, `uv run ruff check .`, `uv run ty check`, `uv run pytest`
- Python ratchet: `bash .claude/hooks/python-ratchet.sh` (counts in `.lint-baseline-python` may only go down; `--update` after a fix)
- TypeScript (per package `decky-plugin/`, `site/`; pnpm, Biome, vitest): `pnpm verify` (plugin) or `pnpm verify:all` (site) = lint, types, spell, knip, tests, build
- Release build for the Deck: `cargo zigbuild --release --locked --target x86_64-unknown-linux-gnu.2.31 -p fg-layer`

## Hard rules

- English only in code, comments, docs, commits. Commit messages: short, human, no AI attribution.
- Names are full words (`device`, not `dev`); no abbreviations except Vulkan spec names.
- Code reads without comments: rename, extract, use an enum or a const first. Comment rules: `.claude/rules/comments.md`. Every `unsafe` block has a `// SAFETY:` comment naming the invariant.
- No `unwrap()` outside tests; `expect("...")` only for a violated invariant. Never panic across an `extern "system"` entry point.
- `#[expect(lint, reason = "...")]`, never bare `#[allow]`.
- Booleans that travel together become an enum or a struct; a function with more than 7 parameters takes a struct.
- Delete dead code and unused imports in the same change. No compatibility stubs.
- New global state needs a reason; prefer a context struct passed in. Statics only at the C entry points.
- A change that alters behaviour, settings or structure updates its docs in the same change.

## Gotchas

- `QUEUE_LOCK` serialises the game's queue use, acquire and present while presentation is on; the present hook holds it through copy, plan, generate and blit, so keep that work short.
- Timing series are sampled one call in sixteen; do not add per-call atomics to hooks.
- A refactor must not change recorded output: run the tests and the gate before and after.
