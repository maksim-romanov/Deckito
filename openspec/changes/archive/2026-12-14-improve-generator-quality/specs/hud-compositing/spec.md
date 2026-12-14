# Spec Delta

## Purpose

How the game's HUD appears in a generated frame: the HUD of the presented frame is placed over the generated scene without per-game regions, so opaque HUD stays sharp and translucent HUD shows the moving scene.

## ADDED Requirements

### Requirement: HUD comes from the presented frame

The system SHALL estimate, for every pixel, how much of the presented frame is HUD by comparing the presented frame with the game's colour without HUD, and SHALL compose that HUD over the generated scene. A pixel with no HUD SHALL show the generated frame unchanged.

#### Scenario: Opaque HUD element
- **WHEN** a pixel is fully covered by an opaque HUD element
- **THEN** the generated frame differs from the presented frame's colour at that pixel by no more than 0.04 per channel, and by no more than one 8-bit step for a black element

#### Scenario: Pixel without HUD
- **WHEN** the presented frame differs from the colour without HUD by no more than `hud_tolerance`
- **THEN** the generated frame shows the generated scene at that pixel

### Requirement: Translucent HUD shows the moving scene

The system SHALL show the generated scene, not the real frame, through a translucent HUD element, so that the scene under the element moves with the scene around it.

#### Scenario: Frosted minimap
- **WHEN** a translucent element covers moving scenery and the generated frame is at t = 0.5
- **THEN** the scenery seen through the element matches the scenery outside it, with no discontinuity at the element's border

### Requirement: Generated frame at the end of the gap equals the real frame

The system SHALL produce, at t = 1, a HUD area equal to the presented frame wherever the HUD is clearly present; faint HUD (an estimated coverage below 0.13) blends in smoothly.

#### Scenario: Frame at t = 1
- **WHEN** a generated frame is made at t = 1
- **THEN** every pixel with an estimated HUD coverage of at least 0.13 equals the presented frame's pixel within one 8-bit step

### Requirement: No per-game HUD regions

The system SHALL NOT require screen regions, coordinates or element lists to place the HUD.

#### Scenario: HUD at a new position
- **WHEN** a HUD element appears in a place no profile mentions
- **THEN** the element is composed like any other HUD element

### Requirement: Generator errors do not show through the HUD

The system SHALL bound how far the scene seen through a translucent HUD element may differ from the real current scene, so that a wrong generated scene is not exposed through the element.

#### Scenario: Fast camera turn
- **WHEN** the generated scene is far from the real scene under a translucent element
- **THEN** the colour shown through the element differs from the real scene by no more than 0.10 per channel, scaled by the element's transparency

### Requirement: Game post-processing is not HUD

The system SHALL treat differences up to `hud_tolerance` between the presented frame and the colour without HUD as noise, so that sharpening and grain applied after the copy do not mark scene pixels as HUD.

#### Scenario: Sharpened scene edge
- **WHEN** a scene edge differs from the colour without HUD by less than `hud_tolerance`
- **THEN** that pixel shows the generated scene, not the presented frame

### Requirement: HUD handling stays within the GPU budget

The system SHALL NOT raise the GPU time of a generated frame on the Steam Deck OLED by more than 0.1 ms, and SHALL NOT need an extra copy of a previous presented frame.

#### Scenario: Measured on the Deck
- **WHEN** the generator is timed with the Vulkan timestamp queries before and after the change
- **THEN** the difference per generated frame is at most 0.1 ms
