# 0003. Start with RDR2 on native Vulkan

Status: Accepted

## Decision

First game: RDR2 on native Vulkan.

## Why

The layer does not need DX12; on DX12 through vkd3d the Deck loses FPS.

## Revisit if

The game stops working on Vulkan.
