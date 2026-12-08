# fgref

CPU reference of the algorithm. Every GPU pass in `crates/fg-gpu` must match this code on golden images before it is trusted.

```sh
uv sync
uv run pytest
```
