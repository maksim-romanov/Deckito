# 0017. Run x3 from 30 real frames

Status: Accepted

## Decision

×3 from 30 real frames on 90 Hz, `real_fps_limit` holds the game at 30.

## Why

The display is 90 Hz; more than 30 real frames at ×3 overloads the present queue.

## Current state

Auto selection is implemented as `auto` + `target_fps` (stepped) and `exact_fill` (exact fill up to the target). In a Deck test on 2026-12-11 manual ×3 (30 to 90) pleased the user more than Auto; manual mode stays the main one. `fill_cap` (off by default) keeps the game at 30 while `exact_fill` tops up dips with up to 3 generated frames; untested on the Deck. `fill_even` (off by default) shows an interpolated frame in place of a real one that misses a display slot (the game's own swapchain image is overwritten after the interpolation has read it); on a real 10 800-frame trace it cut repeats and judder versus both fixed x3 and the top-up fill, at +6 ms over fixed x3; untested on the Deck.
