# 0012. Use one TOML profile per game

Status: Accepted

## Decision

Game profiles are part of the core: one TOML per game, chosen by the executable name (or `DECKFG_PROFILE`), reloaded live.

## Why

Different games need different settings; changing them without a restart is convenient.

## Revisit if

Parameters turn out too tied to one game.
