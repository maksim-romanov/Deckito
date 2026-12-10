//! Small FPS read-out drawn into the corner of the presented frame: a bitmap font rendered on the
//! CPU into a BGRA strip that the layer copies onto the swapchain image.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};

pub(crate) const MARGIN: i32 = 16;
pub(crate) const MAX_WIDTH: u32 = 256;
pub(crate) const MAX_HEIGHT: u32 = 96;
const SCALE: u32 = 3;
const PADDING: u32 = 2;
const REFRESH: Duration = Duration::from_millis(500);

pub(crate) struct Bitmap {
    pub(crate) width: u32,
    pub(crate) height: u32,
    pub(crate) bgra: Vec<u8>,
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
        _ => [0; 7],
    }
}

/// White text on an opaque black box, clamped to `MAX_WIDTH` x `MAX_HEIGHT`.
pub(crate) fn render(lines: &[String]) -> Bitmap {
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
                    for dy in 0..SCALE {
                        for dx in 0..SCALE {
                            let (x, y) = (x0 + dx, y0 + dy);
                            if x < width && y < height {
                                let index = ((y * width + x) * 4) as usize;
                                bgra[index..index + 3].fill(255);
                            }
                        }
                    }
                }
            }
        }
    }
    Bitmap { width, height, bgra }
}

pub(crate) fn lines(real_fps: u32, shown_fps: u32) -> Vec<String> {
    vec![format!("REAL {real_fps}"), format!("SHOWN {shown_fps}")]
}

pub(crate) static REAL_EMA_MICROS: AtomicU64 = AtomicU64::new(0);
pub(crate) static SHOWN_EMA_MICROS: AtomicU64 = AtomicU64::new(0);

/// Exponential average of an interval, weight 1/10 for the newest sample.
pub(crate) fn fold_interval(average: &AtomicU64, micros: u64) {
    let current = average.load(Ordering::Relaxed);
    let next = if current == 0 {
        micros
    } else {
        (current * 9 + micros) / 10
    };
    average.store(next, Ordering::Relaxed);
}

pub(crate) fn rate(average: &AtomicU64) -> u32 {
    match average.load(Ordering::Relaxed) {
        0 => 0,
        micros => (1_000_000.0 / micros as f64).round() as u32,
    }
}

static LAST_REFRESH: Mutex<Option<Instant>> = Mutex::new(None);

/// True at most every half second, so the strip is not rewritten every frame.
pub(crate) fn refresh_due() -> bool {
    let mut last = LAST_REFRESH.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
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
        let bitmap = render(&lines(45, 90));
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

    #[test]
    fn different_numbers_give_different_pixels() {
        assert_ne!(render(&lines(45, 90)).bgra, render(&lines(46, 90)).bgra);
    }

    #[test]
    fn interval_average_and_rate() {
        let average = AtomicU64::new(0);
        fold_interval(&average, 22_000);
        assert_eq!(rate(&average), 45);
        for _ in 0..50 {
            fold_interval(&average, 11_000);
        }
        assert!((89..=91).contains(&rate(&average)));
        assert_eq!(rate(&AtomicU64::new(0)), 0);
    }
}
