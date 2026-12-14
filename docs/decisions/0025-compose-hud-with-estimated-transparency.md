# 0025. Compose the HUD with an estimated transparency

Status: Accepted

## Decision

The HUD of the presented frame is composed over the generated scene. Per pixel the shader estimates the smallest HUD coverage that explains the presented pixel over the colour without HUD, ignoring differences up to `hud_tolerance`, and shows the generated scene through the uncovered share. The scene seen through a translucent element may differ from the real scene by at most 0.10 per channel.

## Why

On 20 recorded triplets the HUD area gains 0.7 dB over the hard threshold and the circle cut-outs, with the same output outside the HUD (`uv run fg-hud`, [quality/README.md](../../quality/README.md)). The threshold left speckle inside the translucent minimap and a seam on the border of every cut-out; this needs no screen regions.

## Cost

An opaque saturated colour over a mid-tone scene of a similar colour is read as slightly translucent, so it can differ from the presented pixel by up to 0.04 per channel. `hold_circle` and `hud_threshold` are removed from profiles.

## Revisit if

A game draws its HUD before post-processing that changes colours (the estimate then sees the HUD as scene), or a two-frame estimate becomes cheap enough to copy the previous presented frame.
