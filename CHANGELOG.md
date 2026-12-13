# Changelog

Format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/). Versions follow [Semantic Versioning](https://semver.org/).

## [0.1.1]

### Added
- Up to four generated frames between real ones (up to ×5), and burst recording for quality checks.
- The plugin shows its version in the panel title.

### Changed
- The plugin panel no longer shows frame rates; they stay in the overlay.
- Dragging the comparison divider or the timeline on the website no longer selects page text.
- Layer, quality tooling and both frontends were reorganised into layers with stricter checks; recorded output is unchanged.

## [0.1.0]

First public release. Alpha quality: tested on one Steam Deck OLED, SteamOS 3.9, with Red Dead Redemption 2 on its native Vulkan path.

### Added
- Vulkan layer that inserts one or two generated frames between real ones (×2 and ×3), with an auto mode that targets a given fps.
- Frame generator built from the game's depth and motion vectors: depth-ordered scatter, hole filling and a fallback to the real frame.
- Even presentation pacing, per-game profiles and panic containment in the layer.
- Decky Loader plugin: per-game switch, launch option helper, live fps read-out.
- Installer, uninstaller and log collector, with checksums.
- Live demo with a before and after player and a layer stack.
