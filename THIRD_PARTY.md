# Third-party components

Deckito is MIT licensed (`LICENSE`). It links or bundles the following.

## Rust (the layer)

| Crate | License |
|---|---|
| `ash` 0.38 | MIT OR Apache-2.0 |

The shipped layer depends only on `ash` and the workspace crates `fg-core` and `fg-gpu` (`cargo tree -p fg-layer`). The benchmark tool `fg-bench` also uses `libloading` (ISC) and is not distributed.

## Decky plugin (bundled into `dist/index.js`)

| Package | License |
|---|---|
| `@decky/ui`, `@decky/api` | LGPL-2.1 |
| `react-icons` | MIT |
| `tslib` | 0BSD |

The LGPL packages are used unmodified. Their license texts ship in the plugin zip under `licenses/`. Their sources are at https://github.com/SteamDeckHomebrew/decky-frontend-lib and https://github.com/SteamDeckHomebrew/decky-loader. Build tooling (`@decky/rollup`, `rollup`, `typescript`) is not distributed.

## Not included

No game frames, recordings or game assets are part of the repository or the release. `reference/out/*.png` are synthetic test patterns. Recorded RDR2 clips used for local experiments live in an ignored `data/` folder and must never be published.

Deckito is not affiliated with Valve Corporation or Rockstar Games.
