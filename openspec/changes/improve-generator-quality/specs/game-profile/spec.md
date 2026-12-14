# Spec Delta

## ADDED Requirements

### Requirement: HUD tolerance

The system SHALL accept `hud_tolerance` as a finite number of at least 0, with default 0.03, as the difference between the presented frame and the colour without HUD that is still treated as game post-processing and not as HUD.

#### Scenario: Default tolerance
- **WHEN** the profile does not set `hud_tolerance`
- **THEN** the tolerance is 0.03

#### Scenario: Negative tolerance
- **WHEN** the profile contains `hud_tolerance = -0.1`
- **THEN** the profile is rejected and the layer stays off

## MODIFIED Requirements

### Requirement: Strict parsing

The system SHALL reject a profile that contains an unknown key, an unknown `mode` or `logging` value, a boolean other than `true` or `false`, or a non-finite number. The keys `hold_circle` and `hud_threshold` are unknown keys. A rejected profile SHALL leave the layer off and its error SHALL be reported once.

#### Scenario: Unknown key
- **WHEN** the profile contains `speed = 3`
- **THEN** the profile is rejected and the layer stays off

#### Scenario: Loose boolean
- **WHEN** the profile contains `overlay = True`
- **THEN** the profile is rejected

#### Scenario: Removed key
- **WHEN** the profile contains `hold_circle = 0.12, 0.82, 0.14`
- **THEN** the profile is rejected and the layer stays off

### Requirement: Comments and byte order mark

The system SHALL ignore `#` comments, including after a value, and a leading byte order mark.

#### Scenario: Trailing comment
- **WHEN** a line reads `hud_tolerance = 0.1 # strict`
- **THEN** the value is 0.1
