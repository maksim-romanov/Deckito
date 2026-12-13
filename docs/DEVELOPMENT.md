# Development

Prerequisites: Rust (the toolchain in `rust-toolchain.toml`), [uv](https://docs.astral.sh/uv/) for Python, pnpm for `site/` and `decky-plugin/`. A release build also needs `cargo-zigbuild`, `zig`, the `x86_64-unknown-linux-gnu` target, `zip` and GNU tar.

## Check a change

```sh
cargo test --workspace
scripts/lint.sh               # rustfmt, clippy, ruff, Biome; --fix rewrites the files
quality/gate.sh               # the generator's output must match the golden hash
python3 scripts/check_docs.py # links and file names in the Markdown files
```

`quality/gate.sh` needs `cargo build --release -p fg-bench` and local dumps in `data/`; recordings are never committed. How to make them: [DIAGNOSTICS.md](DIAGNOSTICS.md). Benchmarks: [quality/README.md](../quality/README.md). The CPU reference is checked with `uv sync && uv run pytest`.

## Change a shader

Shaders live in `crates/fg-gpu/shaders`. Rebuild the SPIR-V with `glslangValidator -V` (`crates/fg-gpu/shaders/build.sh`) and commit it; CI fails when the committed SPIR-V is stale. A deliberate change of the generator's output updates `quality/golden.sha256` in its own commit.

## Release

Set the new version in `Cargo.toml`, merge, then push a matching tag:

```sh
git tag v<version> && git push origin v<version>
```

The `release` workflow builds the archive, the Decky plugin zip and `install.sh` (from `scripts/get-deckito.sh`), attests the archive and the plugin zip (tags only) and publishes a GitHub Release. It fails when the tag and the crate version differ. Pushes to `main` that touch `crates/`, `decky-plugin/`, `deploy/`, `scripts/`, `Cargo.*` or the toolchain run the same build without publishing.

A local build: `scripts/build-release.sh`.

## Landing page

```sh
cd site && pnpm install && pnpm dev     # http://localhost:4321/Deckito-LFG/
pnpm lint && pnpm check && pnpm test && pnpm build && pnpm verify && pnpm budget
```

A scene is a folder in `site/src/scenes/<name>/`, built from recorded dumps:

```sh
uv run python scripts/make_scene.py --dumps data/diag/163060 --first 210040 --count 31 --name run --order 1 --title "On foot"
uv run python scripts/make_scene.py --thumbs-only --name run    # only (re)build the timeline thumbnails
```

Add or delete a scene folder and rebuild; the page lists whatever is there. Pushes to `main` that touch `site/` deploy to GitHub Pages (`.github/workflows/pages.yml`).

## README animation

```sh
uv run python scripts/make_readme_animation.py      # docs/media/pipeline.webp, from the layers of the "run" scene
```

Needs numpy and Pillow with AVIF and WebP support. Re-render it only when the pipeline changes: every new version adds about 4 MB to the history.

## Deck tools

`tools/deck/` has helper scripts that run against a Deck over `ssh deck` (screenshots, input, flip and rate measurements, game restart).
