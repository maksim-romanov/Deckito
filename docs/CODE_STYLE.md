# Code style

Part A is enforced by tools. Part B is checked by the reviewer (`rust-reviewer`) and in review: no tool measures it. Vocabulary: `docs/GLOSSARY.md`.

## A. Enforced

| Rule | Enforced by |
|---|---|
| Formatting | `cargo fmt`, `ruff format` (hook on every edit) |
| Warnings fail the build | `clippy -D warnings` in CI and in the opt-in pre-commit hook (`git config core.hooksPath .githooks`) |
| Lint counts only go down; a lint at zero becomes `deny` | `.lint-baseline` (pre-commit hook), `.lint-baseline-python` (CI too), `[workspace.lints]` |
| One `unsafe` operation per block, with `// SAFETY:` | `multiple_unsafe_ops_per_block`, `undocumented_unsafe_blocks` |
| Function at most 100 lines | `too_many_lines` (ratcheted: some functions still exceed it) |
| At most 7 parameters, at most 3 bools | `too_many_arguments`, `fn_params_excessive_bools` (denied) |
| No `dbg!`, `todo!`, `unimplemented!` | `dbg_macro`, `todo`, `unimplemented` (denied) |
| No `unwrap` outside tests | `unwrap_used` (ratcheted: a few remain) |
| Explicit numeric casts, lossless ones through `From` | `cast_lossless` (denied), other `cast_*` lints (ratcheted) |
| English only, no AI attribution in commits | review; no tool checks it |

The 100-line limit is a ceiling, not a target. Split by meaning (see B1), never to satisfy the counter.

## B. Readability

1. **Depth over fragmentation.** A module has a small interface and hides its complexity. A function is extracted when it has a name that says what it does; a wrapper that only forwards is removed.
2. **One level of abstraction per function.** A function either orchestrates named steps or does the low-level work, not both.
3. **The name states the purpose.** The reader understands a function from its name and signature without opening the functions it calls. Names say what and why, not how.
4. **One term per concept**, taken from `docs/GLOSSARY.md`, the same in code, logs, configuration and documents. A new concept is added to the glossary in the same change.
5. **Read top to bottom.** A file starts with a `//!` comment: purpose and what the module does not do. Public items first, details below. A variable is declared next to its first use.
6. **Flat control flow.** Early return, `?` and `let ... else` instead of nesting. Control flow is not hidden inside a callee: the caller decides.
7. **Types carry meaning.** An enum instead of several booleans or a magic integer, a newtype or `Duration` instead of a bare number with a unit. A call site never has a bare `true` or `false` argument.
8. **Constants are named.** A literal with a unit or a reason becomes a `const` with the unit in the name (`_micros`, `_bytes`) and a one-line reason if it was tuned.
9. **Code reads without comments.** Rename, extract or use a type before commenting; a comment states a hidden constraint or an invariant, one line, never what the code says (`.claude/rules/comments.md`). A public item documents a contract only where the signature cannot: errors, panics, safety.
10. **Iterators and loops: the one that reads shorter and plainer.** A chain longer than about four adapters becomes a loop or named steps. On the hot path the measured result decides.
11. **Consistency.** One way of doing the same thing: error style, ordering of items in a file, naming of tests (a test name is a sentence stating the behaviour).
12. **No cleverness.** A macro, generic or trait is introduced only when plain code is clearly worse. No speculative generality, no parameter nobody passes.
13. **Locality.** Related code lies together. State is passed explicitly; a new `static` needs a written reason.
14. **Dead code is deleted in the same change**, along with unused imports.

## C. Performance and readability

Two zones, fixed by the list below.

| Zone | Code |
|---|---|
| Hot | the game's render thread and what it calls (in `crates/fg-layer/src` and `crates/fg-core/src`): `present.rs`, `copy_stage.rs`, `generate_stage.rs`, `generate.rs`, `schedule.rs`, `pacing.rs`, `fill.rs`, `even.rs`, `tracking.rs`, `registry.rs`, `sync.rs`, `store.rs`, `roles.rs`, `timing.rs`; the presenter thread (`presenter.rs`); `crates/fg-gpu` and its shaders |
| Cold | configuration, start-up, logging, recording and dumps, telemetry outside the hook, `fg-bench`, tests, all Python and tools |

Rules:

1. Cold zone: readability wins. No micro-optimisation.
2. Hot zone: write the readable form first. Replace it with a faster form only with a measurement, and put the numbers before and after in the commit or in `docs/decisions/`.
3. Code that fits its budget (about 1 ms of layer work per real frame, lock waits within the measured values) is not optimised further at the cost of readability.
4. A hard-to-read fast form is isolated in a small named function with a comment giving the reason and the measured gain, and a test pins its behaviour; the plain version stays as the reference in the test when feasible.
5. Optimisation never weakens safety or stability: `SAFETY` comments, no panic across the Vulkan boundary and priority 1 of the principles come first.
6. No optimisation by guess: read the timing series first.

The hot-zone list is a first draft from the module documentation; correct it when a module changes zone.

## Review test

For a changed function an unfamiliar reader answers in one sentence what it does, from its name and signature alone. If not, rename or restructure before merging.

## References

Ousterhout, "A Philosophy of Software Design" (deep modules); Rust API Guidelines; rust-analyzer style guide (control flow, parameter structs, visibility). Stated from general knowledge, not re-verified for this project.

## D. TypeScript (decky-plugin, site)

| Rule | Enforced by |
|---|---|
| Strict types, no `any`, no `!`, indexed access and optional fields checked | `tsconfig` (`strict`, `noUncheckedIndexedAccess`, `exactOptionalPropertyTypes`), Biome |
| Imports sorted, no cycles, no barrel files | Biome `organizeImports`, `noImportCycles`, `noBarrelFile` |
| Dependencies point inward (see `.claude/rules/frontend-architecture.md`) | Biome `noRestrictedImports` per layer |
| Function cognitive complexity within the limit (plugin 12, site 19: the site number may only go down) | Biome `noExcessiveCognitiveComplexity` |
| No dead exports, files or dependencies | `knip` |
| Words spelled, project words in `project-words.txt` | `cspell` |
| Logic in `domain` / `application` covered (90% statements) | vitest coverage thresholds |
| Plugin bundle and site first load within budget | `site/scripts/check-budget.mjs`, `pnpm build` |

Readability (B) applies as is: depth over fragmentation, one level of abstraction, names state purpose, constants named. Performance (C): the plugin polls once per 2 s and publishes immutable snapshots; the site hot path is the WebGL frame loop, so it allocates nothing per frame.
