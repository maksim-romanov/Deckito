#!/usr/bin/env bash
# Runs every formatter and linter in check mode. `--fix` rewrites the files instead.
set -euo pipefail
cd "$(dirname "$0")/.."

if [[ "${1:-}" == "--fix" ]]; then
    cargo fmt --all
    cargo clippy --workspace --all-targets --fix --allow-dirty --allow-staged -- -D warnings
    uvx ruff format .
    uvx ruff check --fix .
    (cd decky-plugin && pnpm exec biome check --write .)
    (cd site && pnpm exec biome check --write .)
else
    cargo fmt --all --check
    cargo clippy --workspace --all-targets -- -D warnings
    uvx ruff format --check .
    uvx ruff check .
    (cd decky-plugin && pnpm exec biome check .)
    (cd site && pnpm lint && pnpm check)
fi
