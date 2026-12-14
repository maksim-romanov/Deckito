# Contributing

Deckito is an alpha for the Steam Deck: tested on one Deck OLED and one game (RDR2). It is meant to grow game by game ([docs/GOALS.md](docs/GOALS.md)). Today the buffer search is tuned on RDR2, so a second game usually needs changes there as well as a profile.

Open an issue first for anything bigger than a fix. For a game, send: the game and its graphics API, the SteamOS and Proton versions, the log and, if you can, a recording ([docs/DIAGNOSTICS.md](docs/DIAGNOSTICS.md)).

A feature or a behaviour change is proposed with [OpenSpec](https://github.com/Fission-AI/OpenSpec) before the code: a folder in `openspec/changes/<name>/` with a proposal, a design, a task list and the changed requirements, archived when the work is done. Fixes need no proposal. The `openspec` command line needs Node 22.20 or newer: `npm install -g @fission-ai/openspec`.

## First hour

1. Read the [README](README.md), then [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) (it ends with a map from topic to module) and [docs/PRINCIPLES.md](docs/PRINCIPLES.md).
2. Build and test: `cargo test --workspace`. Other prerequisites and the full set of checks: [docs/DEVELOPMENT.md](docs/DEVELOPMENT.md).
3. Skim [docs/CODE_STYLE.md](docs/CODE_STYLE.md) and [docs/GLOSSARY.md](docs/GLOSSARY.md); the project uses the glossary's words in code, logs and docs.
4. Find the module you change in the code map and read its `//!` comment first.

## Before a pull request

- `scripts/lint.sh`, `cargo test --workspace`, `python3 scripts/check_docs.py` and `quality/gate.sh` pass. The gate needs local frame dumps; if you cannot run it, say so in the pull request.
- A deliberate generator change updates `quality/golden.sha256` in its own commit.
- A change that alters behaviour, settings or structure updates its docs in the same pull request. A new decision gets a file in [docs/decisions/](docs/decisions/README.md).
- Commit messages: conventional prefix (`feat`, `fix`, `docs`, `refactor`), one short paragraph of what and why.
- Recorded game frames (`data/`) are never committed.

AI coding agents read [AGENTS.md](AGENTS.md).
