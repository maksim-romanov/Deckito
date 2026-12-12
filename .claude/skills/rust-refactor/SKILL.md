---
name: rust-refactor
description: Refactor this Rust workspace in small, test-guarded steps (split long functions, replace boolean flags with enums, add SAFETY comments, remove statics). Use only when asked to refactor or clean up Rust code.
disable-model-invocation: true
---

# Rust refactor procedure

One change type per step, one step per commit. Never mix a refactor with a behaviour change.

## Per step

1. State the step in one line (for example "extract `plan_slots` from `present_scheduled`") and the files it touches.
2. Run the safety net first: `cargo test --workspace` and `bash quality/gate.sh`. A red start means stop and report.
3. If the code has no test pinning its behaviour, write a characterisation test first (assert today's output on pure logic).
4. Make the change.
5. Run `cargo fmt --all`, `cargo clippy --workspace --all-targets --locked -- -D warnings`, `cargo test --workspace`, `bash quality/gate.sh`, and `bash .claude/hooks/lint-ratchet.sh`.
6. Red result: revert the step (do not fix forward). Green: update `.lint-baseline` with `--update` if counts dropped, and commit.

## Ask the user first (red lines)

- The `FGTRACE3` trace format, config keys, or log line formats.
- Lock order or what runs under `QUEUE_LOCK` or the state mutex.
- Anything on the game's render thread: it needs a Deck measurement, not only tests.
- Release profile settings (`panic`, `lto`) and public item names used by docs.

## Playbook

- Long function: extract by phase into named functions; pass a small struct instead of many arguments; no behaviour edits.
- Boolean flags: an enum or a struct with named fields; the compiler finds every use.
- Statics: move state into a context struct created once and reached through one static at the entry point; keep each move in its own commit.
- `unsafe`: split blocks to one operation, add `// SAFETY:`, then give the function a safe wrapper when the invariant is local.
- Casts: replace a bare `as` with `try_from` or a named helper where the range is not obvious; leave obvious widening alone.
- Finished lint: when a count in `.lint-baseline` hits 0, move that lint to `[workspace.lints]` in `Cargo.toml` and delete its line.
