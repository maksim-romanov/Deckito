# Performance

Measured on a Deck OLED in the RDR2 city, 90 Hz, ×3 (30 real fps become 90 shown).

| | |
|---|---|
| Generation cost | ~3.7 ms GPU for two frames |
| Shown interval | p50 11.1 ms, p95 12-14 ms |
| Frames lost | 1-2% |
| Added latency | about one real frame |

RDR2 is CPU-bound in forests and cities, so when real fps drops, shown fps drops with it. Resource budgets and the measurement method: [BUDGETS.md](BUDGETS.md).
