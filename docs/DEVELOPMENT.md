# Development

```sh
cargo test --workspace
scripts/lint.sh               # rustfmt, clippy, ruff, Biome; --fix rewrites the files
quality/gate.sh                # the generator's output must match the golden hash
scripts/build-release.sh       # needs cargo-zigbuild, zig, pnpm, zip
```

Shaders live in `crates/fg-gpu/shaders`; rebuild SPIR-V with `glslangValidator -V`. The CPU reference is checked with `cd reference && uv sync && uv run pytest`. Benchmarks: [quality/README.md](../quality/README.md).

## Release

Set the new version in `Cargo.toml`, merge, then push a matching tag:

```sh
git tag v<version> && git push origin v<version>
```

The `release` workflow builds the archive, the Decky plugin zip and `install.sh` (from `scripts/get-deckito.sh`), attests them and publishes a GitHub Release. It fails when the tag and the crate version differ. Pushes to `main` that touch the build run the same build without publishing.

## Landing page

```sh
cd site && pnpm install && pnpm dev     # http://localhost:4321/Deckito/
pnpm lint && pnpm check && pnpm test && pnpm build && pnpm verify && pnpm budget
```

A scene is a folder in `site/src/scenes/<name>/`, built from recorded dumps (never published):

```sh
python3 scripts/make-scene.py --dumps data/diag/163060 --first 210040 --count 31 --name run --order 1 --title "On foot"
python3 scripts/make-scene.py --thumbs-only --name run    # only (re)build the timeline thumbnails
```

Add or delete a scene folder and rebuild; the page lists whatever is there. Pushes to `main` that touch `site/` deploy to GitHub Pages (`.github/workflows/pages.yml`).

## README animation

```sh
python3 scripts/make-readme-animation.py      # docs/media/pipeline.webp, from the layers of the "run" scene
```

Needs numpy and Pillow with AVIF and WebP support. Re-render it only when the pipeline changes: every new version adds about 4 MB to the history.

## Deck tools

`tools/deck/` has helper scripts that run against a Deck over `ssh deck` (screenshots, input, flip and rate measurements, game restart).
