# 0013. Ship a single RDR2 profile

Status: Accepted

## Decision

Currently the only profile is `rdr2`, and a profile holds settings only. The search for the velocity, depth and HUD-less buffers is fixed in code and tuned on RDR2.

## Why

The goal is RDR2 only. Other games need that search generalised (formats, velocity encoding, VKD3D-Proton) before a profile can be enough.

## Revisit if

A second game works with the search as it is, or the search moves into the profile.
