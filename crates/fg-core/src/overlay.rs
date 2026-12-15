//! Small FPS read-out drawn into the corner of the presented frame: a bitmap font rendered on the
//! CPU into a BGRA strip that the layer copies onto the swapchain image.

use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

pub const MARGIN: i32 = 16;
pub const MAX_WIDTH: u32 = 256;
pub const MAX_HEIGHT: u32 = 128;
const SCALE: u32 = 3;
const PADDING: u32 = 2;
const REFRESH: Duration = Duration::from_millis(250);
const RATE_WINDOW_MICROS: u32 = 1_000_000;
const LOW_WINDOW_MICROS: u32 = 10_000_000;
pub const STAMP_CAPACITY: u32 = 1024;
const MOST_STAMPS: usize = STAMP_CAPACITY as usize;
const LOW_MIN_INTERVALS: usize = 20;

pub struct Bitmap {
    pub width: u32,
    pub height: u32,
    pub bgra: Vec<u8>,
}

fn glyph(character: char) -> [u8; 7] {
    match character {
        '0' => [0b01110, 0b10001, 0b10011, 0b10101, 0b11001, 0b10001, 0b01110],
        '1' => [0b00100, 0b01100, 0b00100, 0b00100, 0b00100, 0b00100, 0b01110],
        '2' => [0b01110, 0b10001, 0b00001, 0b00010, 0b00100, 0b01000, 0b11111],
        '3' => [0b11110, 0b00001, 0b00001, 0b01110, 0b00001, 0b00001, 0b11110],
        '4' => [0b00010, 0b00110, 0b01010, 0b10010, 0b11111, 0b00010, 0b00010],
        '5' => [0b11111, 0b10000, 0b11110, 0b00001, 0b00001, 0b10001, 0b01110],
        '6' => [0b00110, 0b01000, 0b10000, 0b11110, 0b10001, 0b10001, 0b01110],
        '7' => [0b11111, 0b00001, 0b00010, 0b00100, 0b01000, 0b01000, 0b01000],
        '8' => [0b01110, 0b10001, 0b10001, 0b01110, 0b10001, 0b10001, 0b01110],
        '9' => [0b01110, 0b10001, 0b10001, 0b01111, 0b00001, 0b00010, 0b01100],
        'R' => [0b11110, 0b10001, 0b10001, 0b11110, 0b10100, 0b10010, 0b10001],
        'E' => [0b11111, 0b10000, 0b10000, 0b11110, 0b10000, 0b10000, 0b11111],
        'A' => [0b01110, 0b10001, 0b10001, 0b11111, 0b10001, 0b10001, 0b10001],
        'L' => [0b10000, 0b10000, 0b10000, 0b10000, 0b10000, 0b10000, 0b11111],
        'S' => [0b01111, 0b10000, 0b10000, 0b01110, 0b00001, 0b00001, 0b11110],
        'H' => [0b10001, 0b10001, 0b10001, 0b11111, 0b10001, 0b10001, 0b10001],
        'O' => [0b01110, 0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b01110],
        'W' => [0b10001, 0b10001, 0b10001, 0b10101, 0b10101, 0b10101, 0b01010],
        'N' => [0b10001, 0b11001, 0b10101, 0b10011, 0b10001, 0b10001, 0b10001],
        '-' => [0, 0, 0, 0b11111, 0, 0, 0],
        '.' => [0, 0, 0, 0, 0, 0b01100, 0b01100],
        _ => [0; 7],
    }
}

/// White text on an opaque black box, clamped to `MAX_WIDTH` x `MAX_HEIGHT`.
pub fn render(lines: &[String]) -> Bitmap {
    let columns = lines.iter().map(|line| line.chars().count()).max().unwrap_or(0) as u32;
    let width = (PADDING * 2 * SCALE + (columns * 6).saturating_sub(1) * SCALE).clamp(1, MAX_WIDTH);
    let height = (PADDING * 2 * SCALE + (lines.len() as u32 * 8).saturating_sub(1) * SCALE).clamp(1, MAX_HEIGHT);
    let mut bgra = vec![0u8; (width * height * 4) as usize];
    for pixel in bgra.as_chunks_mut::<4>().0 {
        pixel[3] = 255;
    }
    for (row, line) in lines.iter().enumerate() {
        for (column, character) in line.chars().enumerate() {
            for (glyph_row, bits) in glyph(character).iter().enumerate() {
                for glyph_column in 0..5u32 {
                    if (bits >> (4 - glyph_column)) & 1 == 0 {
                        continue;
                    }
                    let x0 = PADDING * SCALE + (column as u32 * 6 + glyph_column) * SCALE;
                    let y0 = PADDING * SCALE + (row as u32 * 8 + glyph_row as u32) * SCALE;
                    fill_block(&mut bgra, (width, height), (x0, y0));
                }
            }
        }
    }
    Bitmap { width, height, bgra }
}

/// Paints one scaled glyph pixel white, clipped to the bitmap.
fn fill_block(bgra: &mut [u8], (width, height): (u32, u32), (x0, y0): (u32, u32)) {
    for y in (y0..y0 + SCALE).take_while(|&y| y < height) {
        for x in (x0..x0 + SCALE).take_while(|&x| x < width) {
            let index = ((y * width + x) * 4) as usize;
            bgra[index..index + 3].fill(255);
        }
    }
}

fn figure(value: f32) -> String {
    if value > 0.0 {
        format!("{value:.1}")
    } else {
        "--".to_string()
    }
}

pub fn lines(real: Rates, shown: Rates) -> Vec<String> {
    vec![
        format!("REAL {}", figure(real.average)),
        format!(" LOW {}", figure(real.low)),
        format!("SHOWN {}", figure(shown.average)),
        format!(" LOW {}", figure(shown.low)),
    ]
}

#[derive(Clone, Copy, Default, Debug, PartialEq)]
pub struct Rates {
    pub average: f32,
    pub low: f32,
}

/// Microseconds since the first call, wrapping after about 71 minutes; only differences matter.
pub fn now_micros() -> u32 {
    static START: OnceLock<Instant> = OnceLock::new();
    START.get_or_init(Instant::now).elapsed().as_micros() as u32
}

fn age(now: u32, stamp: u32) -> u32 {
    let elapsed = now.wrapping_sub(stamp);
    if elapsed > u32::MAX / 2 {
        0
    } else {
        elapsed
    }
}

/// Timestamps of the most recent frames: the rate over the last second and the rate of the
/// slowest 1% of frames over the last ten. One thread pushes; any thread reads.
#[repr(align(64))]
pub struct RateWindow {
    head: AtomicU32,
    stamps: [AtomicU32; MOST_STAMPS],
}

impl Default for RateWindow {
    fn default() -> Self {
        Self::new()
    }
}

impl RateWindow {
    pub const fn new() -> RateWindow {
        RateWindow {
            head: AtomicU32::new(0),
            stamps: [const { AtomicU32::new(0) }; MOST_STAMPS],
        }
    }

    /// Records a frame and returns the time since the previous one.
    pub fn push(&self, at: u32) -> Option<u32> {
        let head = self.head.load(Ordering::Relaxed);
        let previous =
            (head > 0).then(|| self.stamps[(head as usize).wrapping_sub(1) % MOST_STAMPS].load(Ordering::Relaxed));
        self.stamps[head as usize % MOST_STAMPS].store(at, Ordering::Relaxed);
        self.head.store(head.wrapping_add(1), Ordering::Release);
        previous.map(|previous| at.wrapping_sub(previous))
    }

    /// How many frames have been pushed; frame `n` is the `n`-th push, counted from 0.
    pub fn pushed(&self) -> u32 {
        self.head.load(Ordering::Acquire)
    }

    /// The stamp of frame `index`; only the last `STAMP_CAPACITY` frames are still there.
    pub fn stamp(&self, index: u32) -> u32 {
        self.stamps[index as usize % MOST_STAMPS].load(Ordering::Relaxed)
    }

    pub fn rates(&self, now: u32) -> Rates {
        let head = self.head.load(Ordering::Acquire);
        let len = (head as usize).min(MOST_STAMPS);
        let at =
            |back: usize| self.stamps[(head as usize).wrapping_sub(1 + back) % MOST_STAMPS].load(Ordering::Relaxed);
        let within = |window: u32| (0..len).take_while(|&back| age(now, at(back)) <= window).count();

        let recent = within(RATE_WINDOW_MICROS);
        let average = if recent >= 2 {
            let (newest, oldest) = (at(0), at(recent - 1));
            let mean = newest.wrapping_sub(oldest) / (recent as u32 - 1);
            let end = if age(now, newest) > mean.saturating_mul(2) {
                now
            } else {
                newest
            };
            let span = end.wrapping_sub(oldest).max(1);
            (recent as u32 - 1) as f32 * 1_000_000.0 / span as f32
        } else {
            0.0
        };

        let counted = within(LOW_WINDOW_MICROS);
        let mut intervals = [0u32; MOST_STAMPS];
        let count = counted.saturating_sub(1);
        for (back, interval) in intervals[..count].iter_mut().enumerate() {
            *interval = at(back).wrapping_sub(at(back + 1));
        }
        let low = if count >= LOW_MIN_INTERVALS {
            let slowest = ((count as f32) * 0.99).ceil() as usize;
            let pick = slowest.saturating_sub(1).min(count - 1);
            let (_, value, _) = intervals[..count].select_nth_unstable(pick);
            1_000_000.0 / (*value).max(1) as f32
        } else {
            0.0
        };
        Rates { average, low }
    }
}

pub static REAL_FRAMES: RateWindow = RateWindow::new();
pub static SHOWN_FRAMES: RateWindow = RateWindow::new();

static LAST_REFRESH: Mutex<Option<Instant>> = Mutex::new(None);

/// True at most every half second, so the strip is not rewritten every frame.
pub fn refresh_due() -> bool {
    let mut last = LAST_REFRESH.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let now = Instant::now();
    if last.is_some_and(|previous| now.duration_since(previous) < REFRESH) {
        return false;
    }
    *last = Some(now);
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn render_draws_white_text_on_a_black_box() {
        let bitmap = render(&lines(
            Rates {
                average: 45.0,
                low: 40.0,
            },
            Rates {
                average: 90.0,
                low: 85.0,
            },
        ));
        assert_eq!(bitmap.bgra.len(), (bitmap.width * bitmap.height * 4) as usize);
        assert_eq!(&bitmap.bgra[..4], &[0, 0, 0, 255]);
        let white = bitmap
            .bgra
            .as_chunks::<4>()
            .0
            .iter()
            .filter(|pixel| pixel[0] == 255)
            .count();
        assert!(white > 100, "text pixels: {white}");
        assert!(bitmap.width <= MAX_WIDTH && bitmap.height <= MAX_HEIGHT);
    }

    fn steady(window: &RateWindow, interval_micros: u32, frames: u32) -> u32 {
        for index in 0..frames {
            window.push(index * interval_micros);
        }
        (frames - 1) * interval_micros
    }

    #[test]
    fn steady_rates_are_exact() {
        for (interval, expected) in [(33_333, 30.0), (11_111, 90.0), (22_222, 45.0)] {
            let window = RateWindow::new();
            let now = steady(&window, interval, 400);
            let rates = window.rates(now);
            assert!((rates.average - expected).abs() < 0.1, "{rates:?}");
            assert!((rates.low - expected).abs() < 0.2, "{rates:?}");
        }
    }

    #[test]
    fn a_short_dip_shows_in_low_but_not_in_the_average_window() {
        let window = RateWindow::new();
        let mut at = 0;
        for index in 0..300 {
            at += if (150..154).contains(&index) { 50_000 } else { 11_111 };
            window.push(at);
        }
        let rates = window.rates(at);
        assert!(rates.low < 22.0 && rates.low > 18.0, "{rates:?}");
        assert!(rates.average > 70.0, "{rates:?}");
    }

    #[test]
    fn frames_older_than_a_second_leave_the_average() {
        let window = RateWindow::new();
        let mut at = steady(&window, 33_333, 100);
        for _ in 0..100 {
            at += 11_111;
            window.push(at);
        }
        let rates = window.rates(at);
        assert!((rates.average - 90.0).abs() < 0.5, "{rates:?}");
    }

    #[test]
    fn a_stalled_game_falls_towards_zero() {
        let window = RateWindow::new();
        let last = steady(&window, 33_333, 100);
        let rates = window.rates(last + 900_000);
        assert!(rates.average < 15.0, "{rates:?}");
        assert_eq!(window.rates(last + 11_000_000), Rates::default());
    }

    #[test]
    fn nothing_recorded_reads_as_dashes() {
        assert_eq!(RateWindow::new().rates(5_000_000), Rates::default());
        let text = lines(
            Rates::default(),
            Rates {
                average: 89.64,
                low: 85.0,
            },
        );
        assert_eq!(text, ["REAL --", " LOW --", "SHOWN 89.6", " LOW 85.0"]);
    }

    #[test]
    fn the_four_lines_fit_the_strip() {
        let bitmap = render(&lines(
            Rates {
                average: 29.7,
                low: 24.0,
            },
            Rates {
                average: 89.6,
                low: 85.0,
            },
        ));
        assert!(bitmap.width <= MAX_WIDTH && bitmap.height <= MAX_HEIGHT);
        assert!(bitmap.height > 96);
    }

    #[test]
    fn the_window_matches_the_true_rate_on_the_real_trace() {
        let Ok(path) = std::env::var("FILL_TRACE") else { return };
        let text = std::fs::read_to_string(path).unwrap();
        let arrivals: Vec<u32> = text
            .lines()
            .skip(1)
            .filter_map(|line| line.split(',').next()?.parse().ok())
            .collect();
        let window = RateWindow::new();
        let mut errors = Vec::new();
        let mut next_read = arrivals[0] + 250_000;
        for (index, &at) in arrivals.iter().enumerate() {
            window.push(at);
            if at < next_read || index < 60 {
                continue;
            }
            next_read = at + 250_000;
            let behind = arrivals[..=index]
                .iter()
                .rev()
                .take_while(|&&earlier| at - earlier <= 1_000_000)
                .count();
            let truth = (behind - 1) as f32 * 1_000_000.0 / (at - arrivals[index + 1 - behind]) as f32;
            errors.push((window.rates(at).average - truth).abs());
        }
        errors.sort_by(|left, right| left.partial_cmp(right).unwrap());
        assert!(
            errors[errors.len() * 95 / 100] < 0.05,
            "p95 {}",
            errors[errors.len() * 95 / 100]
        );
    }

    #[test]
    fn different_numbers_give_different_pixels() {
        assert_ne!(
            render(&lines(
                Rates {
                    average: 45.0,
                    low: 40.0
                },
                Rates {
                    average: 90.0,
                    low: 85.0
                }
            ))
            .bgra,
            render(&lines(
                Rates {
                    average: 46.0,
                    low: 40.0
                },
                Rates {
                    average: 90.0,
                    low: 85.0
                }
            ))
            .bgra
        );
    }
}
