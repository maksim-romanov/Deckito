<div align="center">

# Deckito LFG

Low-end Frame Generation for the Steam Deck.<br>
Holds a target fps up to your screen's refresh rate (60 or 90 Hz), at native resolution.

[![CI](https://img.shields.io/github/actions/workflow/status/maksim-romanov/Deckito-LFG/ci.yml?branch=main&style=flat-square&label=CI)](https://github.com/maksim-romanov/Deckito-LFG/actions/workflows/ci.yml)
[![License](https://img.shields.io/badge/license-MIT-blue?style=flat-square)](LICENSE)
![Status](https://img.shields.io/badge/status-alpha-orange?style=flat-square)

[Live demo](https://maksim-romanov.github.io/Deckito-LFG/) &nbsp;·&nbsp; [Install](#install) &nbsp;·&nbsp; [Documentation](docs/README.md)

<br>

[<img src="docs/media/pipeline.webp" alt="Data flow of one generated frame: two real frames, depth, edges and motion go through two warps, holes and fallbacks into the result" width="800">](https://maksim-romanov.github.io/Deckito-LFG/)

</div>

<br>

## Overview

Deckito LFG (Low-end Frame Generation) is a Vulkan layer that inserts generated frames between the real ones. Most frame generators see only the finished picture, so they guess motion and smear the outlines of moving objects. Deckito reads the depth and motion vectors the game already renders and builds each new frame from them. Edges stay sharp and the picture stays at native 1280x800, with no upscaler.

- **Auto or fixed.** Set a target fps, capped at the display's refresh rate (60 or 90 Hz). Auto mode steps between no generation, ×2 and ×3 to hold it; the experimental `exact_fill` adds exactly the missing frames. Or fix ×2 (30 to 60 fps) or ×3 (30 to 90 fps on a 90 Hz screen).
- **Per-game settings.** Each game has a profile with its pacing, overlay and HUD regions.
- **Built for games with FSR or DLSS.** They already render the depth and motion vectors Deckito needs. I have tested only Red Dead Redemption 2, which is why this is alpha. The built-in search for those buffers is tuned on RDR2, so other games may need changes to it.
- **Decky Loader plugin.** Turn it on per game, set a target fps, watch live frame timings.

## Why Deckito

- **Built for low-end hardware.** Most frame generators assume a desktop GPU. Deckito is designed around a 15 W handheld with 16 GB of memory shared by the CPU and GPU. The layer never waits on the game's render thread, every millisecond and megabyte it adds is treated as a cost that must be measured and justified, and it shows the real frame instead of a bad generated one. Logging, telemetry and recording are off by default. Rules: [docs/PRINCIPLES.md](docs/PRINCIPLES.md).
- **Better edges where other tools fall short.** RDR2 and other FSR 2 games have no frame generation of their own. In my tests on RDR2, the existing options (MAKO, OptiScaler) worked worse: outlines smeared, or the frame rate did not improve. There is no measured comparison yet, only my own play-testing.
- **See how it works.** The [live demo](https://maksim-romanov.github.io/Deckito-LFG/) and the animation above show every step of the algorithm: depth, edges, motion, both warps, holes and fallbacks. Pull the layers apart and study them or experiment.
- **Tuned in real play.** I built Deckito to play RDR2 on the Steam Deck and refined the algorithm throughout my playthrough of the game.

## Install

> [!WARNING]
> The layer loads into the game process. Never enable it for games with anti-cheat or online modes.

On the Deck, open Desktop Mode and run this in a terminal. It downloads the latest [release](https://github.com/maksim-romanov/Deckito-LFG/releases/latest), verifies it, and installs the layer and, if Decky Loader is present, the plugin. Run it again to update.

```sh
curl -fsSL https://github.com/maksim-romanov/Deckito-LFG/releases/latest/download/install.sh | bash
```

Set the Steam launch option for the game and keep the Steam frame limit at your target (60 or 90):

```
DISABLE_GAMESCOPE_WSI=1 DECKFG_ENABLE=1 %command%
```

Start the game, then pick a mode and target fps in the plugin. Uninstall, logs and troubleshooting: [docs/INSTALL.md](docs/INSTALL.md). All settings: [docs/SETTINGS.md](docs/SETTINGS.md).

> [!NOTE]
> Alpha. Tested on one Steam Deck OLED, SteamOS 3.9, 1280x800, with one game on its native Vulkan path. The LCD model should work but is untested, and its 60 Hz screen limits output to 60 fps. Other Linux devices with a Vulkan driver may work, untested and unsupported. A SteamOS update can break the layer, and the game can crash or freeze. The layer stays off until you enable it for a game.

## How it works

For each pair of real frames, Deckito moves every pixel along the game's motion vectors, keeps the nearest surface where pixels land on the same spot, fills the holes, and falls back to the real picture where the result is unsure. The animation above shows each step, and the [live demo](https://maksim-romanov.github.io/Deckito-LFG/) lets you pull the layers apart.

Design: [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md). Measurements: [docs/PERFORMANCE.md](docs/PERFORMANCE.md).

## Limitations

- Frames up to 2^20 pixels: 1280x800 fits, 1080p does not.
- gamescope's own WSI layer must be off, so VRR and HDR through gamescope do not work.
- Thin, fast objects and sharp camera turns can still show halos.
- Generated frames multiply real ones. When the game drops real fps, shown fps drops with it. Play on the charger.

## Development

Source layout, build and tests: [docs/DEVELOPMENT.md](docs/DEVELOPMENT.md). Contributing: [CONTRIBUTING.md](CONTRIBUTING.md). Bugs: [open an issue](https://github.com/maksim-romanov/Deckito-LFG/issues/new/choose).

<div align="center">

<sub>MIT licensed. Third-party components: [THIRD_PARTY.md](THIRD_PARTY.md).</sub>

</div>
