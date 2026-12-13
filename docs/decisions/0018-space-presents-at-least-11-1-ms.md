# 0018. Space presents at least 11.1 ms apart

Status: Accepted

## Decision

Presents are at least 11.1 ms apart (`min_present_gap_micros`, default 11100); an interval derived from the smoothed frame time froze the game twice, the constant did not.

## Why

A schedule counted from frame arrival gave 22, 0 and 11 ms intervals in every triple: the layer spends 10-18 ms generating and waiting for images.

## Revisit if

Real presentation times become available.
