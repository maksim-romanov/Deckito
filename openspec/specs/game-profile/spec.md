# game-profile Specification

## Purpose

A profile is the per-game settings file of the layer: where it is found, when it is read, and what the layer does with a missing or invalid file. The keys and their meaning are in `docs/SETTINGS.md`.

## Requirements

### Requirement: Profile location

The system SHALL read the profile of a game from `~/.config/deck-framegen/profiles/<name>.toml`, where `<name>` is the executable name in lower case without the extension. A process with an empty executable name SHALL use `unknown`. When `DECKFG_PROFILE` is set, the system SHALL read that file instead.

#### Scenario: Profile named after the executable
- **WHEN** the game executable is `RDR2.exe`
- **THEN** the system reads `rdr2.toml` from the profiles directory

#### Scenario: Explicit profile file
- **WHEN** `DECKFG_PROFILE` names a file
- **THEN** the system reads that file whatever the executable is called

### Requirement: Missing profile means off

The system SHALL leave the game untouched (`mode` off) when the profile file does not exist, and SHALL NOT report a missing file as an error.

#### Scenario: No profile file
- **WHEN** the profile file does not exist
- **THEN** the layer does not generate frames and no error is logged

### Requirement: Live reload

The system SHALL reload the profile while the game runs when the file has changed.

#### Scenario: Changed file
- **WHEN** the profile file is edited during the game
- **THEN** the new values take effect without restarting the game

### Requirement: Strict parsing

The system SHALL reject a profile that contains an unknown key, an unknown `mode` or `logging` value, a boolean other than `true` or `false`, a non-finite number, or a `hold_circle` that does not have three numbers or that exceeds four circles. A rejected profile SHALL leave the layer off and its error SHALL be reported once.

#### Scenario: Unknown key
- **WHEN** the profile contains `speed = 3`
- **THEN** the profile is rejected and the layer stays off

#### Scenario: Loose boolean
- **WHEN** the profile contains `overlay = True`
- **THEN** the profile is rejected

### Requirement: Comments and byte order mark

The system SHALL ignore `#` comments, including after a value, and a leading byte order mark.

#### Scenario: Trailing comment
- **WHEN** a line reads `hud_threshold = 0.1 # strict`
- **THEN** the value is 0.1

### Requirement: Quiet production defaults

The system SHALL use these defaults for keys a profile does not set: `logging` basic; `recorder`, `telemetry`, `generated_marker`, `overlay`, `auto` and `exact_fill` off; `force_fifo` on; `min_present_gap_micros` 11100; `real_fps_limit` 0; `target_fps` 90.

#### Scenario: Empty profile
- **WHEN** the profile file is empty
- **THEN** every key has its default value
