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

release-please does it ([decision 0028](decisions/0028-release-with-release-please.md)); do not edit versions, tags or `CHANGELOG.md` by hand. After feature or fix commits reach `main`, it keeps one Release PR open with the next version in `Cargo.toml`, `decky-plugin/package.json`, `Cargo.lock` and the changelog. Merge that PR to release: the `release-please` workflow builds the archive, the Decky plugin zip and `install.sh` (from `scripts/get-deckito.sh`), attests the archive and the plugin zip, uploads them to the draft GitHub Release and publishes it. The build fails when the tag and the crate version differ.

Pull requests are squash-merged and the title becomes the commit, so it must read `type(scope)!: description` with type `feat`, `fix`, `perf`, `refactor`, `docs`, `test`, `build`, `ci`, `chore` or `revert`. Only `feat`, `fix` and `perf` appear in the changelog; `!` marks a change that breaks profiles or the install and raises the minor version before 1.0. Force a version with a `Release-As: x.y.z` footer. The `pr-title` workflow checks titles; `.githooks/commit-msg` checks local commits (`git config core.hooksPath .githooks`).

Pushes to `main` that touch `crates/`, `decky-plugin/`, `deploy/`, `scripts/`, `Cargo.*` or the toolchain also run the same build without publishing. A local build: `scripts/build-release.sh`.

## Branches

A pull request's branch is deleted when it is merged. The `branch-cleanup` workflow runs every Monday and deletes the rest: branches whose pull request is closed or merged and that have no newer commits, and branches with no pull request and no commits for 30 days. Run it by hand with `dry_run` on to see the list first.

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

`tools/deck/` has helper scripts that run against a Deck over `ssh deck` (input, flip and rate measurements, logs, dumps).
