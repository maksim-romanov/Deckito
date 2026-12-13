# 0021. Record frames as a burst into a preallocated ring

Status: Accepted

## Decision

Frame recording is a burst into a preallocated ring of cached host memory, filled by the copy stage, written by a low-priority thread.

## Why

The old recorder waited for the queue, allocated per frame and read write-combined memory on the game thread: the game fell to 9 fps, and velocity in pixels per frame came out 2-4 times larger than in play.

## Revisit if

Never
