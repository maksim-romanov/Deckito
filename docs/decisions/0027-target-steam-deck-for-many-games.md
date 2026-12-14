# 0027. Target the Steam Deck game by game, by our own measurements

Status: Accepted

## Decision

The project targets the Steam Deck LCD (60 Hz) and OLED (90 Hz) and grows game by game through per-game profiles. RDR2 is the first game, not the scope. Success is judged by the criteria in [GOALS.md](../GOALS.md); MAKO stays a reference to compare with, not the bar.

## Why

Known hardware and a known game are the advantage over universal generators: each game can be tuned further than a compromise across all games allows. "Not worse than MAKO" made the project a follower and cannot say "better". Our benchmarks already measure quality, rhythm and cost directly.

## Cost

The LCD is a target without a tested device, and only one game is verified; the documents say so. Other games need the buffer search to be generalised ([0013](0013-ship-single-rdr2-profile.md)).

## Revisit if

A device other than the Deck is wanted, or a profile cannot carry a second game without code changes.
