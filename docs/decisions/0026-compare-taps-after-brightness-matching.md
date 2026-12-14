# 0026. Compare the two taps after matching their brightness

Status: Accepted

## Decision

The colour disagreement that drives the fallback to the nearest real frame is measured after each tap is scaled by the square root of the brightness ratio of the two taps (limited to 1/1.5..1.5, bias 0.02), so a global brightness change between frames is not read as motion error.

## Why

On 20 recorded pairs the benchmark's tolerance-band error falls 2.0% and the output improves on 19 of 20 pairs (`uv run fg-evaluate`). It costs two dot products per pixel and no extra fetch.

## Revisit if

A game fades or flashes the whole frame, where the limit of 1.5 keeps the old behaviour.
