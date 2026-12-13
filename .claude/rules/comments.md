# Comments and docs

Code reads without comments. A comment is the last resort, not a habit.

## Before writing a comment, in this order

1. Rename the item so the name says it.
2. Extract the block into a function named for its intent.
3. Replace the literal with a `const`, newtype or `Duration` carrying the unit.
4. Replace the flag or magic number with an enum.
5. Replace the loop or branch ladder with a declarative chain or a table.
6. Only then comment.

## A comment is allowed only for

- a hidden constraint or invariant the types cannot express;
- surprising behaviour or a workaround, with the reason;
- the reason and measured gain of a tuned constant or a hard-to-read fast form;
- an external format or layout (struct, wire, file).

## Shape

- One line. No "this function", "here we", no restating the name or the next line.
- Never narrate history, the PR, or a task; never leave `TODO`/`FIXME` (the lint denies them).
- Commented-out code is deleted.

## Rust

- `///` starts with one summary sentence; add `# Errors`, `# Panics`, `# Safety` only when there is something to say.
- Skip `///` on items whose name and signature already say everything (private helpers, plain fields, obvious getters).
- `// SAFETY:` names the concrete invariant (who guarantees what), never just "valid for this call". The lint requires it; the wording is ours.
- `//!` states purpose and what the module does not do, and the hot zone when it applies.

## Python and TypeScript

- No docstring or JSDoc that restates the name or the signature. Docstrings are not required (`D1xx` is off); add one for a contract: errors, units, side effects.
- A module docstring only when the purpose is not clear from the file name.
