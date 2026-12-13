# 0024. Fill spare swapchain images from a pool

Status: Accepted

## Decision

Spare images come from a pool filled by a worker thread; the game thread never waits for them. Draw and dispatch hooks only on request.

## Why

The wait for a free image cost the game thread 2.4 ms median and 10.9 ms p95 (58% of frames); draw hooks cost a lock and a 272-byte copy per call, about 2200 calls per frame.

## Cost

One more thread polling every 0.3-4 ms; a frame can get fewer generated frames when the pool is short; draw counts in pass listings need the capture request before the game starts.

## Revisit if

Waiting on the game thread with a deadline (the old way).
