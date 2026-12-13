# 0023. Allow up to four generated frames in one gap

Status: Accepted

## Decision

Up to 4 generated frames in one gap (`generated_frames = 4`), phase pull of the even timeline 0.5 ms.

## Why

In a CPU-bound town 2% of real frames needed more than 3; a replay of the trace shows pull 0.5 ms cuts judder from 5.5% to 4.8% there; not replacing real frames or a faster delay descent doubled it.

## Cost

One more output image per lane and 3 more swapchain images.

## Revisit if

Cap of 5 or more, or replacing the real frame less often.
