# fg-layer

Implicit Vulkan layer (`cdylib`) loaded into the game process: hooks `vkQueuePresentKHR`, copies velocity, depth and colour, runs `fg-gpu`, and presents generated frames from its own thread on a fixed schedule. Inactive without `DECKFG_ENABLE=1`. Hooks catch panics and fall back to normal presenting. Settings: [docs/SETTINGS.md](../../docs/SETTINGS.md).
