# 0015. Build the generator on the game's velocity and depth

Status: Accepted

## Decision

The generator is built on the game's velocity and depth: scatter, resolve, interpolate.

## Why

Sharp edges without losing resolution; other generators blurred the picture and left halos on outlines.

## Revisit if

The game stops providing these buffers.
