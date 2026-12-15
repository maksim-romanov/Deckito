//! Real frame times for benchmarks: turns the stamps that `overlay::REAL_FRAMES` takes at every present
//! into the bytes of `frame-clock.bin`. It stamps nothing itself and is called from a worker thread,
//! never from the game's.
//!
//! Layout, little endian. Header, 32 bytes: `FGCLOCK1`, record size u32, reserved u32, the wall clock
//! in microseconds since the Unix epoch u64 and the overlay clock in microseconds u32 read back to
//! back, reserved u32. Then one record per frame: frame index u32 (counted from the first present)
//! and stamp u32 (overlay clock microseconds, wrapping after about 71 minutes). A jump in the index
//! marks frames that were overwritten or dropped before they were written.

use crate::overlay::{RateWindow, STAMP_CAPACITY};

pub const HEADER_BYTES: usize = 32;
const RECORD_SIZE: u32 = 8;
pub const RECORD_BYTES: usize = RECORD_SIZE as usize;
const MAGIC: &[u8; 8] = b"FGCLOCK1";

/// The wall clock and the overlay clock read at the same moment, so stamps can be placed in wall time.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Anchor {
    pub wall_unix_micros: u64,
    pub overlay_micros: u32,
}

#[derive(Default)]
pub struct FrameClock {
    next: Option<u32>,
}

impl FrameClock {
    /// The bytes for the frames pushed since the previous call, or `None` when there are none.
    /// The first batch starts with the header.
    pub fn drain(&mut self, window: &RateWindow, anchor: Anchor) -> Option<Vec<u8>> {
        let pushed = window.pushed();
        let oldest = pushed.saturating_sub(STAMP_CAPACITY);
        let from = self.next.map_or(oldest, |next| next.max(oldest));
        if from >= pushed {
            return None;
        }
        let copied: Vec<(u32, u32)> = (from..pushed).map(|index| (index, window.stamp(index))).collect();
        let still_readable = window.pushed().saturating_sub(STAMP_CAPACITY);
        let first_batch = self.next.is_none();
        self.next = Some(pushed);
        let mut bytes = Vec::with_capacity(HEADER_BYTES + copied.len() * RECORD_BYTES);
        if first_batch {
            bytes.extend_from_slice(&header(anchor));
        }
        for (index, stamp) in copied.into_iter().filter(|(index, _)| *index >= still_readable) {
            bytes.extend_from_slice(&index.to_le_bytes());
            bytes.extend_from_slice(&stamp.to_le_bytes());
        }
        (!bytes.is_empty()).then_some(bytes)
    }
}

fn header(anchor: Anchor) -> [u8; HEADER_BYTES] {
    let mut bytes = [0u8; HEADER_BYTES];
    bytes[0..8].copy_from_slice(MAGIC);
    bytes[8..12].copy_from_slice(&RECORD_SIZE.to_le_bytes());
    bytes[16..24].copy_from_slice(&anchor.wall_unix_micros.to_le_bytes());
    bytes[24..28].copy_from_slice(&anchor.overlay_micros.to_le_bytes());
    bytes
}

#[cfg(test)]
mod tests {
    use super::*;

    const ANCHOR: Anchor = Anchor {
        wall_unix_micros: 1_700_000_000_123_456,
        overlay_micros: 42,
    };

    fn records(bytes: &[u8]) -> Vec<(u32, u32)> {
        bytes
            .as_chunks::<RECORD_BYTES>()
            .0
            .iter()
            .map(|record| {
                (
                    u32::from_le_bytes(record[0..4].try_into().unwrap()),
                    u32::from_le_bytes(record[4..8].try_into().unwrap()),
                )
            })
            .collect()
    }

    fn pushed_window(stamps: impl IntoIterator<Item = u32>) -> RateWindow {
        let window = RateWindow::new();
        for stamp in stamps {
            window.push(stamp);
        }
        window
    }

    #[test]
    fn the_first_batch_starts_with_the_anchor_header() {
        let window = pushed_window([100, 33_400]);
        let bytes = FrameClock::default().drain(&window, ANCHOR).unwrap();
        assert_eq!(&bytes[0..8], b"FGCLOCK1");
        assert_eq!(u32::from_le_bytes(bytes[8..12].try_into().unwrap()), RECORD_SIZE);
        assert_eq!(
            u64::from_le_bytes(bytes[16..24].try_into().unwrap()),
            ANCHOR.wall_unix_micros
        );
        assert_eq!(
            u32::from_le_bytes(bytes[24..28].try_into().unwrap()),
            ANCHOR.overlay_micros
        );
        assert_eq!(records(&bytes[HEADER_BYTES..]), vec![(0, 100), (1, 33_400)]);
    }

    #[test]
    fn later_batches_carry_only_new_frames_and_no_header() {
        let window = pushed_window([10, 20]);
        let mut clock = FrameClock::default();
        clock.drain(&window, ANCHOR).unwrap();
        window.push(30);
        window.push(40);
        let bytes = clock.drain(&window, ANCHOR).unwrap();
        assert_eq!(records(&bytes), vec![(2, 30), (3, 40)]);
        assert!(clock.drain(&window, ANCHOR).is_none());
    }

    #[test]
    fn nothing_is_written_before_the_first_frame() {
        assert!(FrameClock::default().drain(&RateWindow::new(), ANCHOR).is_none());
    }

    #[test]
    fn frames_overwritten_before_the_first_read_leave_a_gap_in_the_index() {
        let total = STAMP_CAPACITY + 300;
        let window = pushed_window((0..total).map(|frame| frame * 10));
        let bytes = FrameClock::default().drain(&window, ANCHOR).unwrap();
        let found = records(&bytes[HEADER_BYTES..]);
        assert_eq!(found.len(), STAMP_CAPACITY as usize);
        assert_eq!(found[0], (300, 3000));
        assert_eq!(found[found.len() - 1], (total - 1, (total - 1) * 10));
    }

    #[test]
    fn frames_overwritten_between_two_reads_show_as_a_jump() {
        let window = pushed_window([1, 2, 3]);
        let mut clock = FrameClock::default();
        clock.drain(&window, ANCHOR).unwrap();
        for frame in 3..(3 + STAMP_CAPACITY + 10) {
            window.push(frame);
        }
        let found = records(&clock.drain(&window, ANCHOR).unwrap());
        assert_eq!(found[0].0, 13);
        assert_eq!(found.len(), STAMP_CAPACITY as usize);
        assert!(found.windows(2).all(|pair| pair[1].0 == pair[0].0 + 1));
    }
}
