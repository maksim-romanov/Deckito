# 0014. Write the core and the layer in Rust

Status: Accepted

## Decision

Core and bench language is Rust; the layer starts in Rust with a rollback rule to C++ (`vkroots`) if the Vulkan stubs prove too fragile.

## Why

Language speed does not decide it: the heavy work is in shaders, the CPU part of the layer is under 1% of a frame. Rust was chosen for safety inside the game process; Lua is ruled out (garbage collector, interpreter).

## Revisit if

The Rust layer needs more than a week for the skeleton or keeps crashing.
