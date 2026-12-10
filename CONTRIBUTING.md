# Contributing

Deckito is an alpha for one device and one game, so changes that keep that scope tight are easiest to take.

- Open an issue first for anything bigger than a fix: say the game, SteamOS version and what you saw.
- Run `scripts/lint.sh`, `cargo test --workspace` and `quality/gate.sh` before a pull request. A deliberate generator change updates `quality/golden.sha256` in its own commit.
- The landing page checks are in [docs/DEVELOPMENT.md](docs/DEVELOPMENT.md).
- Commit messages: conventional prefix (`feat`, `fix`, `docs`, `refactor`), one short paragraph of what and why.
- Recorded game frames (`data/`) are never committed.
