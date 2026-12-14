# Decisions

One file per decision: what was chosen, why, and what would make us revisit it. A decision that changes is replaced by a new file; the old one is marked superseded.

| # | Decision | Status |
|---|---|---|
| [0001](0001-license-mit-original-code.md) | Use the MIT licence and write the code from scratch | Accepted |
| [0002](0002-target-steam-deck-oled.md) | Target the Steam Deck OLED only | Superseded |
| [0003](0003-start-with-rdr2-on-vulkan.md) | Start with RDR2 on native Vulkan | Accepted |
| [0004](0004-use-picture-only-input.md) | Use the picture alone as input | Superseded |
| [0005](0005-interpolate-frames.md) | Interpolate between real frames | Accepted |
| [0006](0006-write-in-rust.md) | Write the layer and bench in Rust | Accepted |
| [0007](0007-store-spirv-in-repository.md) | Write shaders in GLSL and commit the SPIR-V | Accepted |
| [0008](0008-generate-inside-game-process.md) | Generate inside the game process | Accepted |
| [0009](0009-check-gpu-against-python-reference.md) | Check the GPU against a Python reference | Accepted |
| [0010](0010-support-64-bit-only.md) | Support 64-bit games only | Accepted |
| [0011](0011-measure-success-against-mako.md) | Measure success against MAKO | Superseded |
| [0012](0012-use-per-game-profiles.md) | Use one TOML profile per game | Accepted |
| [0013](0013-ship-single-rdr2-profile.md) | Ship a single RDR2 profile | Accepted |
| [0014](0014-write-core-and-layer-in-rust.md) | Write the core and the layer in Rust | Accepted |
| [0015](0015-build-on-game-velocity-and-depth.md) | Build the generator on the game's velocity and depth | Accepted |
| [0016](0016-keep-native-resolution-without-upscaler.md) | Keep native resolution and 90 Hz, no upscaler | Accepted |
| [0017](0017-run-x3-from-30-real-frames.md) | Run x3 from 30 real frames | Accepted |
| [0018](0018-space-presents-at-least-11-1-ms.md) | Space presents at least 11.1 ms apart | Accepted |
| [0019](0019-reject-samples-with-depth-mismatch.md) | Reject samples from a different surface | Accepted |
| [0020](0020-show-real-frame-in-minimap.md) | Show the real frame inside the minimap | Superseded |
| [0021](0021-record-frames-as-preallocated-burst.md) | Record frames as a burst into a preallocated ring | Accepted |
| [0022](0022-generate-on-two-lanes.md) | Generate on two lanes | Accepted |
| [0023](0023-allow-up-to-four-generated-frames.md) | Allow up to four generated frames in one gap | Accepted |
| [0024](0024-fill-spare-images-from-a-pool.md) | Fill spare swapchain images from a pool | Accepted |
| [0025](0025-compose-hud-with-estimated-transparency.md) | Compose the HUD with an estimated transparency | Accepted |
| [0026](0026-compare-taps-after-brightness-matching.md) | Compare the two taps after matching their brightness | Accepted |
| [0027](0027-target-steam-deck-for-many-games.md) | Target the Steam Deck game by game, by our own measurements | Accepted |
| [0028](0028-release-with-release-please.md) | Release with release-please from conventional commits | Accepted |
