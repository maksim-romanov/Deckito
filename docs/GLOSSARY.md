# Glossary

One term per concept, used in code, logs, configuration and documents.

| Term | Meaning |
|---|---|
| Deckito LFG | Low-end Frame Generation: the project name and the technical name of the algorithm and the package |
| real frame | a frame rendered by the game |
| generated frame | a frame produced by the layer between two real frames |
| factor | frames shown per real frame (x2, x3, x4, x5), set by `generated_frames` or chosen by `auto` |
| target fps | the display rate the layer keeps (`target_fps`, 90) |
| real fps limit | cap on real frames per second (`real_fps_limit`) |
| display slot | one display refresh interval (11.11 ms at 90 Hz, 16.67 ms at 60 Hz) |
| copy slot | one entry of the ring that stores the copied game buffers of a real frame |
| fill cap | with `exact_fill`, the real fps the game is held at (`fill_cap`); dips below it are filled with generated frames |
| even fill | every display slot shows its own moment of motion (`fill_even`) |
| velocity, depth, HUD-less colour | the three game buffers found by `roles.rs` |
| roles | the search that finds those buffers by format, size and pass order |
| scatter, resolve, interpolate | the three GPU passes that produce a generated frame |
| hole | a pixel region of a generated frame that no source pixel covers |
| HUD coverage | the share of a presented pixel that is HUD, estimated from the presented frame and the HUD-less colour |
| present hook | the `vkQueuePresentKHR` hook that copies buffers and starts generation |
| presenter | the thread that executes presents on a schedule |
| schedule | the planned display moments of real and generated frames, built by `pacing` |
| spare image | an extra swapchain image used to show a generated frame |
| spare pool | the thread that acquires spare images ahead of time |
| queue lock | `QUEUE_LOCK`, serialises the game's queue use with the layer's |
| profile | the per-game TOML file in `~/.config/deck-framegen/profiles/` |
| gate | `quality/gate.sh`, the regression check on generator output |
| held-out pairs | triplets kept unseen during tuning and read only when a decision is made |
| verified game | a game played through on a Deck with the layer, with its numbers in [PERFORMANCE.md](PERFORMANCE.md); stable additionally needs a recorded hour-long session without a hang ([GOALS.md](GOALS.md)) |
| triplet | two real frames and the real frame between them (ground truth); a generated frame is judged against it |

Open ambiguity: "slot" is used for both a display slot and a copy slot. New code names them in full.
