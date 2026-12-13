# 0022. Generate on two lanes

Status: Accepted

## Decision

Generation runs on two lanes used in turn; a frame goes out without generated frames when both are busy.

## Why

One set of resources forced the game thread to wait for the previous frame's GPU work (generate cost p95 9.3 ms, p99 19.8 ms; the next real interval +5 ms). The GPU orders reuse of store slots by the copy's `ALL_COMMANDS` barrier.

## Cost

One more `FrameGen` and its outputs of GPU memory.

## Revisit if

Waiting briefly, or skipping on a busy lane only.
