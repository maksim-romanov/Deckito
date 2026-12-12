---
paths:
  - "crates/**/*.rs"
---

# Rust, unsafe and FFI

- One unsafe operation per `unsafe` block, with a `// SAFETY:` line naming the invariant (who guarantees what). An `unsafe fn` also wraps its unsafe operations in blocks.
- Soundness boundary is the module: keep fields that carry an invariant private and expose a safe constructor.
- Wrap Vulkan handles that must be destroyed in a type with `Drop`; plain handles stay `Copy` newtypes only when ownership is elsewhere.
- Entry points called by the loader are `extern "system"`, do no work that can panic, and return a `vk::Result` instead.
- Hooks run on the game's threads: no allocation, no `format!`, no blocking lock that can be held for long; take locks with `try_lock` where the work can be skipped. Log through the logger thread.
- Casts: use `try_from` or a named helper when a value can truncate; a bare `as` needs the range to be obvious.
- Functions stay under 100 lines and 7 parameters; long match arms move into named functions.
- Prefer early return, `let ... else`, and `?` over nested `if let`.
