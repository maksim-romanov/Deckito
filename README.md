<div align="center">

<h1>Deckito LFG</h1>

<p>
  Low-end Frame Generation for the Steam Deck, built game by game.<br>
  Holds a target fps up to your screen's refresh rate (60 or 90 Hz), at the Steam Deck's native resolution.
</p>

<p>
  <a href="https://github.com/maksim-romanov/Deckito-LFG/actions/workflows/ci.yml"><img src="https://img.shields.io/github/actions/workflow/status/maksim-romanov/Deckito-LFG/ci.yml?branch=main&style=flat-square&label=CI" alt="CI"></a>
  <a href="https://github.com/maksim-romanov/Deckito-LFG/releases/latest"><img src="https://img.shields.io/github/v/release/maksim-romanov/Deckito-LFG?style=flat-square&label=release" alt="Latest release"></a>
  <img src="https://img.shields.io/badge/platform-Steam%20Deck%20OLED-1a9fff?style=flat-square" alt="Platform: Steam Deck OLED">
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-MIT-blue?style=flat-square" alt="License"></a>
  <img src="https://img.shields.io/badge/status-alpha-orange?style=flat-square" alt="Status: alpha">
</p>

<p>
  <a href="https://maksim-romanov.github.io/Deckito-LFG/">Live demo: before / after</a> ·
  <a href="#install">Install</a> ·
  <a href="docs/README.md">Documentation</a>
</p>

<a href="https://maksim-romanov.github.io/Deckito-LFG/"><img src="docs/media/pipeline.webp" alt="Data flow of one generated frame: two real frames, depth, edges and motion go through two warps, holes and fallbacks into the result" width="800"></a>

</div>

## What it is

A Vulkan layer that inserts generated frames between the real ones on the Steam Deck, so a game that renders 30 fps is shown at 60 or 90. Every game gets its own profile, so each can be tuned further than a generator for all games allows, and anyone can add a game. I built it for Red Dead Redemption 2 and played the game through with it. RDR2 is the only game verified so far, so treat it as an alpha.

See the result and every step of the algorithm in the [live demo](https://maksim-romanov.github.io/Deckito-LFG/): a before / after player and a layer-by-layer view of one generated frame.

- **How it generates.** Compute shaders on the GPU. They take the depth and motion vectors the game already renders, move each pixel along its motion vector (nearest surface wins), fill the holes and fall back to the real picture where unsure. No neural network, no upscaler, native Steam Deck resolution.
- **Cost.** About 1.9 ms of GPU time per generated frame on the Deck OLED (3.7 ms for two). Details: [docs/PERFORMANCE.md](docs/PERFORMANCE.md).
- **Modes.** Auto holds a target fps up to the screen refresh rate (60 or 90 Hz) by choosing no generation, ×2 or ×3; fixed ×2, ×3, or up to ×5 by `generated_frames` in the profile.
- **Which games.** The profile mechanism is for any game; verified games are in the table below. Vulkan and DX12 games that support FSR or DLSS, since those render the depth and motion vectors Deckito reads. DX12 runs through VKD3D-Proton, which ships inside Proton (tested Proton: GE-Proton 11). Only the Vulkan path of RDR2 is verified. Other games may need changes to the buffer search.
- **Decky Loader plugin.** Per-game on/off, Auto with a target fps, manual ×2 and ×3. Frame rates are shown by the overlay.

| Game | Status |
|---|---|
| Red Dead Redemption 2 | verified on Deck OLED, native Vulkan |
| your game | wanted: see [docs/GOALS.md](docs/GOALS.md) |

Goals and how they are measured: [docs/GOALS.md](docs/GOALS.md). Principles (speed, weak hardware, few artifacts): [docs/PRINCIPLES.md](docs/PRINCIPLES.md).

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
> Alpha. Tested on one Steam Deck OLED, SteamOS 3.9, native resolution, with one game on its native Vulkan path. The LCD model should work but is untested, and its 60 Hz screen limits output to 60 fps. Other Linux devices with a Vulkan driver may work, untested and unsupported. A SteamOS update can break the layer, and the game can crash or freeze. The layer stays off until you enable it for a game.

Design: [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md). Measurements: [docs/PERFORMANCE.md](docs/PERFORMANCE.md).

## Limitations

- Frames up to 2^20 pixels: 1280x800 fits, 1080p does not.
- gamescope's own WSI layer must be off, so VRR and HDR through gamescope do not work.
- Thin, fast objects and sharp camera turns can still show halos.
- Generated frames multiply real ones. When the game drops real fps, shown fps drops with it. Play on the charger.

## Development

Source layout, build and tests: [docs/DEVELOPMENT.md](docs/DEVELOPMENT.md). Contributing: [CONTRIBUTING.md](CONTRIBUTING.md). Bugs: [open an issue](https://github.com/maksim-romanov/Deckito-LFG/issues/new/choose).

---

MIT licensed. Third-party components: [THIRD_PARTY.md](THIRD_PARTY.md).
