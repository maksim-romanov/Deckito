# Perception

A player sees frames, not metrics. These are hypotheses, each with a way to test it; none steers a design until tested.

- **Hold time.** Blur while the eye follows motion grows with speed times how long a frame is held: 11.1 ms at 90 Hz, 16.7 ms at 60 Hz. Interpolation shortens it; panel response time matters less. Test: the same clip at ×1 and ×3 on both panels, blind.
- **Even rhythm.** An even display rhythm matters more than the raw frame count. Test: spread of the shown interval against blind preference.
- **Alternation.** At ×2 and ×3 the real frames still arrive at 30 Hz. If real and generated frames differ in sharpness or artifacts, the difference repeats at 30 Hz and may show as pulsing. Test: take a sharpness or error value per shown frame, compare real against generated frames and look at the 30 Hz component of the series, with real 90 fps as control. No peak above the noise refutes it.
- **Pursuit.** While a player follows a character, its image is steady on the retina and the background moves, so artifacts on the character show more; a static HUD slides across the retina, so its ghosting shows most. We have no eye tracker. Test: blind comparison of crops.
- **Masking.** Fast motion hides artifacts that a slow scene exposes. Test: score by motion type ([BENCHMARKS.md](BENCHMARKS.md)).
- **Latency.** Interpolation holds back one real frame by design, about 33 ms at 30 fps; not measured. How much it matters depends on the game.
- **Screen edges.** The screen is about 23 degrees wide at 40 cm (an estimate from the diagonal; 30-50 cm in practice). The centre is sharpest, but the edges stay sensitive to flicker and motion, so they are not ignored. Not tested.

## Method

Blind A/B on the Deck screen at its native rate, used when numbers cannot separate two candidates: one question per trial ("which has more artifacts?"), shuffled order, at least 20 trials per pair with a binomial test, some A-against-A pairs to catch bias, fixed brightness and distance. The author knows the artifacts, so add other viewers.

PSNR, SSIM and LPIPS rank candidates; none replaces viewing.

Reading: ITU-T P.910 (subjective video quality methods); Watson, "High frame rates and human vision: a view through the window of visibility", 2013.
