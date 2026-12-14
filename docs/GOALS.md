# Goals

Deckito LFG is a frame generator for the Steam Deck, tuned game by game: one profile per game instead of one compromise for all ([decision 0027](decisions/0027-target-steam-deck-for-many-games.md)). Quality is decided by measurement and by looking at the frames.

| Goal | Done when | Today |
|---|---|---|
| Fit the Deck's budget on both models (OLED 90 Hz, LCD 60 Hz) | GPU, CPU and memory stay within [BUDGETS.md](BUDGETS.md) | OLED observed; LCD untested |
| A new game needs a profile, not engine changes | a second game works through its profile | not yet: the buffer search is code tuned on RDR2 ([0013](decisions/0013-ship-single-rdr2-profile.md)) |
| Quality is measured and viewed | the benchmarks in [quality/README.md](../quality/README.md) pass and the crops look right | 3 scenes of one game; temporal stability only partly |
| Even rhythm, low latency, low power, no hangs | each is measured on the Deck | shown interval and lost frames observed; latency, power, heat and a long session not measured |

A change may not lower a criterion below its value in the last release without a recorded reason.

Games and their status: the table in the [README](../README.md). To add a game, write a profile ([SETTINGS.md](SETTINGS.md)); today the buffer search is tuned on RDR2, so expect to change it too. What to send: [CONTRIBUTING.md](../CONTRIBUTING.md). A game counts as verified when it has been played through on a Deck with the layer and its numbers are in [PERFORMANCE.md](PERFORMANCE.md). It counts as stable when a recorded hour-long session shows no hang; no game has that record yet.
