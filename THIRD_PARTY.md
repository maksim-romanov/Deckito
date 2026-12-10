# Third-party components

deck-framegen is MIT licensed (`LICENSE`). It links or bundles the following.

## Rust (the layer)

| Crate | License |
|---|---|
| `ash` 0.38 | MIT OR Apache-2.0 |
| `libloading` 0.8 | ISC |
| Two further transitive crates | MIT OR Apache-2.0 |

The list comes from `cargo metadata`; regenerate it before each release.

## Decky plugin (bundled into `dist/index.js`)

| Package | License |
|---|---|
| `@decky/ui`, `@decky/api` | LGPL-2.1 |
| `react-icons` | MIT |
| `tslib` | 0BSD |

The LGPL packages are used unmodified. Their sources are at https://github.com/SteamDeckHomebrew/decky-frontend-lib and https://github.com/SteamDeckHomebrew/decky-loader. Build tooling (`@decky/rollup`, `rollup`, `typescript`) is not distributed.

## Not included

No game frames, recordings or game assets are part of the repository or the release. `reference/out/*.png` are synthetic test patterns. Recorded RDR2 clips used for local experiments live in an ignored `data/` folder and must never be published.

deck-framegen is not affiliated with Valve Corporation or Rockstar Games.
