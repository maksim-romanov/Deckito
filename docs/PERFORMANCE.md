# Performance

Observed on a Deck OLED in the RDR2 city, 90 Hz, ×3 (30 real fps become 90 shown), 2026-12-10. No raw trace is stored, so treat these as observations until the benchmark suite records them ([BENCHMARKS.md](BENCHMARKS.md)).

| | |
|---|---|
| Generation cost | ~3.7 ms GPU for two frames |
| Layer CPU per frame | 0.33 ms |
| Shown interval | p50 11.1 ms, p95 12-14 ms |
| Frames lost | 1-2% |
| Added latency | one real frame by design, not measured |

RDR2 is CPU-bound in forests and cities, so when real fps drops, shown fps drops with it. Targets: [BUDGETS.md](BUDGETS.md).
