# Changelog

Format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/). Versions follow [Semantic Versioning](https://semver.org/).

## [0.1.0]

First public release. Alpha quality: tested on one Steam Deck OLED, SteamOS 3.9, with Red Dead Redemption 2 on its native Vulkan path.

### Added
- Vulkan layer that inserts one or two generated frames between real ones (×2 and ×3), with an auto mode that targets a given fps.
- Frame generator built from the game's depth and motion vectors: depth-ordered scatter, hole filling and a fallback to the real frame.
- Even presentation pacing, per-game profiles and panic containment in the layer.
- Decky Loader plugin: per-game switch, launch option helper, live fps read-out.
- Installer, uninstaller and log collector, with checksums.
- Live demo with a before and after player and a layer stack.
