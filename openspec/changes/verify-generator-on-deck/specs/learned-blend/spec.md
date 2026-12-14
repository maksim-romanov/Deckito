# Spec Delta

## Purpose

The optional learned blend: a small convolutional network that decides how to mix the two warped frames and the generated frame, in place of hand-tuned thresholds. It is off until a measured cost and a measured gain justify it.

## ADDED Requirements

### Requirement: Learned blend is off by default

The system SHALL keep the learned blend off unless a profile turns it on, and with it off SHALL produce output identical to a build without it.

#### Scenario: Default profile
- **WHEN** a profile does not set the learned blend
- **THEN** the generated frames match the recorded golden hash

### Requirement: Cost bound on the Deck

The system SHALL NOT add more than 0.5 ms of GPU time per generated frame on the Steam Deck OLED at 1280x800 when the learned blend is on.

#### Scenario: Timed on the Deck
- **WHEN** the generator runs with the learned blend on and off on the same recording
- **THEN** the difference per generated frame, from timestamp queries, is at most 0.5 ms

### Requirement: Gain measured on held-out clips

The system SHALL NOT ship the learned blend turned on by default unless, on clips not used for training, it improves the quality benchmark overall and in every scene category by a recorded margin.

#### Scenario: Held-out evaluation
- **WHEN** the quality benchmark runs on held-out clips
- **THEN** the learned blend is not worse than the hand-tuned blend on any category, and the result is recorded in `docs/PERFORMANCE.md`

### Requirement: Original weights and attributed code

The system SHALL use weights trained by this project on its own recordings, and SHALL list any borrowed third-party code in `THIRD_PARTY.md` with its licence.

#### Scenario: Borrowed convolution shader
- **WHEN** the convolution shader is derived from an MIT-licensed project
- **THEN** the copyright notice and licence are kept in the file and listed in `THIRD_PARTY.md`

### Requirement: Weights fit the layer without allocation

The system SHALL load the weights once when the layer starts and SHALL NOT allocate for them on the game's render thread.

#### Scenario: Frame with learned blend on
- **WHEN** a frame is generated with the learned blend on
- **THEN** no memory is allocated on the render thread for the weights
