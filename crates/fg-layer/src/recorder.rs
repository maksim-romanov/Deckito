//! Burst recorder logic that needs no GPU: trigger parsing, slot layout, the ring of slots and
//! the low-priority writer thread that turns filled slots into raw files.

use ash::vk;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Arc;

pub const TARGETS: usize = 4;
pub const TARGET_NAMES: [&str; TARGETS] = ["copy_velocity", "copy_depth", "copy_hudless", "swapchain"];
pub const DEFAULT_SLOTS: usize = 24;
const ALIGNMENT: u64 = 4096;
/// Frames between arming and the first recorded frame, enough for the memory to be prepared.
pub const ARM_LEAD_FRAMES: u64 = 90;

#[derive(Debug, PartialEq, Clone, Copy)]
pub enum Start {
    At(u64),
    Now,
}

#[derive(Debug, PartialEq, Clone, Copy)]
pub struct Burst {
    pub start: Start,
    pub count: u32,
}

/// Parses `first_frame:count` or `now:count`.
pub fn parse_burst(text: &str) -> Option<Burst> {
    let (start, count) = text.trim().split_once(':')?;
    let count: u32 = count.trim().parse().ok().filter(|count| *count > 0)?;
    let start = match start.trim() {
        "now" => Start::Now,
        frame => Start::At(frame.parse().ok()?),
    };
    Some(Burst { start, count })
}

/// Bytes of frame files this process has written, so a session cannot outgrow the dump budget.
pub static WRITTEN_BYTES: AtomicU64 = AtomicU64::new(0);

/// How many of the `requested` frames still fit in `limit` after `written` bytes.
pub fn allowed_frames(requested: u32, frame_bytes: u64, written: u64, limit: u64) -> u32 {
    let room = limit.saturating_sub(written);
    let fitting = room.checked_div(frame_bytes).unwrap_or(u64::MAX);
    u32::try_from(fitting).map_or(requested, |fitting| fitting.min(requested))
}

pub fn align_up(value: u64) -> u64 {
    value.div_ceil(ALIGNMENT) * ALIGNMENT
}

#[derive(Debug, PartialEq, Clone, Copy)]
pub struct SlotLayout {
    pub offsets: [u64; TARGETS],
    pub sizes: [u64; TARGETS],
    pub total: u64,
}

pub fn slot_layout(sizes: [u64; TARGETS]) -> SlotLayout {
    let mut offsets = [0; TARGETS];
    let mut cursor = 0;
    for (offset, size) in offsets.iter_mut().zip(sizes) {
        *offset = cursor;
        cursor += align_up(size);
    }
    SlotLayout {
        offsets,
        sizes,
        total: cursor,
    }
}

pub fn file_name(frame: u64, target: &str) -> String {
    format!("dump-{frame:06}-{target}.raw")
}

pub fn index_line(frame: u64, target: usize, format: vk::Format, width: u32, height: u32, elapsed_ns: u64) -> String {
    format!(
        "{} format={format:?} {width}x{height} t_ns={elapsed_ns}\n",
        file_name(frame, TARGET_NAMES[target])
    )
}

pub fn gap_line(frame: u64, reason: &str) -> String {
    format!("frame {frame} not recorded: {reason}\n")
}

#[derive(Debug, PartialEq, Clone, Copy)]
pub struct Submitted {
    pub frame: u64,
    pub elapsed_ns: u64,
    pub store_slot: usize,
    pub generation: u64,
    pub swapchain: bool,
}

#[derive(Debug, PartialEq, Clone, Copy)]
enum SlotState {
    Free,
    Reserved,
    Submitted(Submitted),
    Writing,
}

pub struct Ring {
    states: Vec<SlotState>,
}

impl Ring {
    pub fn new(slot_count: usize) -> Ring {
        Ring {
            states: vec![SlotState::Free; slot_count],
        }
    }

    pub fn acquire(&mut self) -> Option<usize> {
        let slot = self.states.iter().position(|state| *state == SlotState::Free)?;
        self.states[slot] = SlotState::Reserved;
        Some(slot)
    }

    pub fn release_reserved(&mut self, slot: usize) {
        if self.states[slot] == SlotState::Reserved {
            self.states[slot] = SlotState::Free;
        }
    }

    pub fn submit(&mut self, slot: usize, submitted: Submitted) {
        if self.states[slot] == SlotState::Reserved {
            self.states[slot] = SlotState::Submitted(submitted);
        }
    }

    /// Moves every submitted slot whose GPU work is finished to the writing state.
    pub fn take_completed(&mut self, is_done: impl Fn(&Submitted) -> bool) -> Vec<(usize, Submitted)> {
        let mut completed = Vec::new();
        for (slot, state) in self.states.iter_mut().enumerate() {
            if let SlotState::Submitted(submitted) = *state {
                if is_done(&submitted) {
                    *state = SlotState::Writing;
                    completed.push((slot, submitted));
                }
            }
        }
        completed
    }

    pub fn finish_writing(&mut self, slot: usize) {
        if self.states[slot] == SlotState::Writing {
            self.states[slot] = SlotState::Free;
        }
    }

    /// Frees every slot, used when the frames in flight can no longer be trusted.
    pub fn reset(&mut self) {
        for state in &mut self.states {
            if *state != SlotState::Writing {
                *state = SlotState::Free;
            }
        }
    }

    pub fn is_idle(&self) -> bool {
        self.states.iter().all(|state| *state == SlotState::Free)
    }
}

/// Start of the persistently mapped record memory, shared with the writer thread.
#[derive(Clone, Copy)]
pub struct Mapped {
    pub pointer: *mut u8,
}

// SAFETY: the writer reads only slots the ring handed over, and the memory outlives the thread:
// the session joins the writer before the memory is destroyed.
unsafe impl Send for Mapped {}

pub struct WriteFile {
    pub target: usize,
    pub offset: u64,
    pub len: u64,
}

pub struct WriteJob {
    pub slot: usize,
    pub frame: u64,
    pub files: Vec<WriteFile>,
}

pub struct Writer {
    jobs: Option<Sender<WriteJob>>,
    finished: Receiver<usize>,
    handle: Option<std::thread::JoinHandle<()>>,
    pub ready: Arc<AtomicBool>,
}

impl Writer {
    /// Starts the thread; it first touches every page of the record memory so the game thread
    /// never takes the page faults, then waits for jobs.
    pub fn spawn(directory: String, mapped: Mapped, total_bytes: u64, slot_bytes: u64) -> Writer {
        let (job_sender, job_receiver) = channel::<WriteJob>();
        let (finished_sender, finished) = channel::<usize>();
        let ready = Arc::new(AtomicBool::new(false));
        let thread_ready = ready.clone();
        let handle = std::thread::Builder::new()
            .name("deckfg-record-writer".into())
            .spawn(move || {
                let mapped = mapped;
                lower_priority();
                // SAFETY: pointer maps total_bytes of host-visible memory that the session keeps alive until it joins this thread.
                unsafe { std::ptr::write_bytes(mapped.pointer, 0, total_bytes as usize) };
                thread_ready.store(true, Ordering::Release);
                for job in job_receiver {
                    for file in &job.files {
                        let start = job.slot as u64 * slot_bytes + file.offset;
                        // SAFETY: start + len lies inside the mapped region (slot offset plus file offset, len from the job), within one slot the ring handed to this writer.
                        let file_pointer = unsafe { mapped.pointer.add(start as usize) };
                        // SAFETY: file_pointer addresses len initialised bytes (zeroed above, then filled by the GPU copy) that nothing writes while the slot is handed over.
                        let bytes = unsafe { std::slice::from_raw_parts(file_pointer, file.len as usize) };
                        let path = format!("{directory}/{}", file_name(job.frame, TARGET_NAMES[file.target]));
                        if write_file(&path, bytes).is_ok() {
                            WRITTEN_BYTES.fetch_add(file.len, Ordering::Relaxed);
                        }
                    }
                    let _ = finished_sender.send(job.slot);
                }
            })
            .ok();
        Writer {
            jobs: Some(job_sender),
            finished,
            handle,
            ready,
        }
    }

    pub fn is_ready(&self) -> bool {
        self.ready.load(Ordering::Acquire)
    }

    pub fn submit(&self, job: WriteJob) -> bool {
        self.jobs.as_ref().is_some_and(|sender| sender.send(job).is_ok())
    }

    pub fn finished_slots(&self) -> Vec<usize> {
        self.finished.try_iter().collect()
    }

    /// Closes the queue and waits for the thread, so the memory can be freed afterwards.
    pub fn stop(mut self) {
        self.jobs = None;
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}

/// Writes with `O_DIRECT` when the buffer and length are page aligned, so the burst does not
/// fill the page cache of a 16 GB machine shared with the game; falls back to a plain write.
fn write_file(path: &str, bytes: &[u8]) -> std::io::Result<()> {
    #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
    {
        use std::io::Write as _;
        use std::os::unix::fs::OpenOptionsExt;
        const O_DIRECT: i32 = 0o40000;
        let aligned =
            (bytes.len() as u64).is_multiple_of(ALIGNMENT) && (bytes.as_ptr() as u64).is_multiple_of(ALIGNMENT);
        if aligned {
            let direct = std::fs::OpenOptions::new()
                .write(true)
                .create(true)
                .truncate(true)
                .custom_flags(O_DIRECT)
                .open(path);
            if let Ok(mut file) = direct {
                if file.write_all(bytes).is_ok() {
                    return Ok(());
                }
            }
        }
    }
    std::fs::write(path, bytes)
}

#[cfg(target_os = "linux")]
pub(crate) fn lower_priority() {
    const SCHED_IDLE: i32 = 5;
    #[repr(C)]
    struct SchedParam {
        priority: i32,
    }
    extern "C" {
        fn sched_setscheduler(pid: i32, policy: i32, param: *const SchedParam) -> i32;
    }
    let param = SchedParam { priority: 0 };
    // SAFETY: pid 0 is the calling thread; `param` is a live repr(C) struct that outlives the call.
    unsafe {
        sched_setscheduler(0, SCHED_IDLE, std::ptr::from_ref(&param));
    }
}

#[cfg(not(target_os = "linux"))]
pub(crate) fn lower_priority() {}

#[cfg(test)]
mod tests {
    use super::*;

    fn submitted(frame: u64) -> Submitted {
        Submitted {
            frame,
            elapsed_ns: frame * 10,
            store_slot: 0,
            generation: frame,
            swapchain: true,
        }
    }

    #[test]
    fn the_budget_limits_how_many_frames_fit() {
        assert_eq!(allowed_frames(20, 16, 0, 1000), 20);
        assert_eq!(allowed_frames(20, 16, 700, 1000), 18);
        assert_eq!(allowed_frames(20, 16, 990, 1000), 0);
        assert_eq!(allowed_frames(20, 16, 1000, 1000), 0);
        assert_eq!(allowed_frames(20, 16, 2000, 1000), 0);
        assert_eq!(allowed_frames(20, 0, 0, 1000), 20);
    }

    #[test]
    fn burst_parses_frame_and_now() {
        assert_eq!(
            parse_burst("12000:20\n"),
            Some(Burst {
                start: Start::At(12000),
                count: 20
            })
        );
        assert_eq!(
            parse_burst(" now : 8 "),
            Some(Burst {
                start: Start::Now,
                count: 8
            })
        );
    }

    #[test]
    fn burst_rejects_garbage() {
        for text in ["", "12000", "12000:0", "x:5", "12000:-1", "now:", ":5"] {
            assert_eq!(parse_burst(text), None, "{text:?}");
        }
    }

    #[test]
    fn layout_aligns_every_target_to_a_page() {
        let layout = slot_layout([4_096_000, 4_096_000, 4_096_000, 4_096_000]);
        assert_eq!(layout.offsets, [0, 4_096_000, 8_192_000, 12_288_000]);
        assert_eq!(layout.total, 16_384_000);
        let odd = slot_layout([100, 5000, 1, 4096]);
        assert_eq!(odd.offsets, [0, 4096, 12288, 16384]);
        assert!(odd.offsets.iter().all(|offset| offset % 4096 == 0));
        assert_eq!(odd.total, 20480);
    }

    #[test]
    fn ring_runs_a_slot_through_every_state() {
        let mut ring = Ring::new(2);
        let first = ring.acquire().unwrap();
        let second = ring.acquire().unwrap();
        assert_eq!(ring.acquire(), None);
        ring.submit(first, submitted(1));
        ring.release_reserved(second);
        assert_eq!(ring.acquire(), Some(second));
        let completed = ring.take_completed(|_| false);
        assert!(completed.is_empty());
        let completed = ring.take_completed(|entry| entry.frame == 1);
        assert_eq!(completed, vec![(first, submitted(1))]);
        assert_eq!(ring.take_completed(|_| true), vec![]);
        assert!(!ring.is_idle());
        ring.finish_writing(first);
        ring.release_reserved(second);
        assert!(ring.is_idle());
    }

    #[test]
    fn ring_ignores_calls_in_the_wrong_state() {
        let mut ring = Ring::new(1);
        ring.finish_writing(0);
        ring.submit(0, submitted(1));
        assert!(ring.is_idle());
        let slot = ring.acquire().unwrap();
        ring.finish_writing(slot);
        assert_eq!(ring.acquire(), None);
    }

    #[test]
    fn reset_keeps_slots_the_writer_still_reads() {
        let mut ring = Ring::new(3);
        let writing = ring.acquire().unwrap();
        ring.submit(writing, submitted(1));
        ring.take_completed(|_| true);
        let waiting = ring.acquire().unwrap();
        ring.submit(waiting, submitted(2));
        ring.reset();
        assert_eq!(ring.acquire(), Some(1));
        assert_eq!(ring.acquire(), Some(2));
        assert_eq!(ring.acquire(), None);
        ring.finish_writing(writing);
        assert_eq!(ring.acquire(), Some(0));
    }

    #[test]
    fn index_line_keeps_the_dump_file_name() {
        let line = index_line(7000, 2, vk::Format::B10G11R11_UFLOAT_PACK32, 1280, 800, 42);
        assert!(line.starts_with("dump-007000-copy_hudless.raw format="));
        assert!(line.ends_with("1280x800 t_ns=42\n"));
        assert_eq!(file_name(7000, "swapchain"), "dump-007000-swapchain.raw");
    }

    #[test]
    fn gap_line_names_frame_and_reason() {
        assert_eq!(gap_line(5, "no free slot"), "frame 5 not recorded: no free slot\n");
    }

    #[test]
    fn writer_writes_each_target_and_returns_the_slot() {
        let directory = std::env::temp_dir().join(format!("deckfg-writer-{}", std::process::id()));
        std::fs::create_dir_all(&directory).unwrap();
        let slot_bytes = 8192u64;
        let mut memory = vec![0u8; (slot_bytes * 2) as usize];
        let mapped = Mapped {
            pointer: memory.as_mut_ptr(),
        };
        let writer = Writer::spawn(directory.to_str().unwrap().into(), mapped, 0, slot_bytes);
        while !writer.is_ready() {
            std::thread::yield_now();
        }
        memory[slot_bytes as usize..slot_bytes as usize + 4].copy_from_slice(&[1, 2, 3, 4]);
        assert!(writer.submit(WriteJob {
            slot: 1,
            frame: 9,
            files: vec![WriteFile {
                target: 1,
                offset: 0,
                len: 4
            }],
        }));
        let mut finished = Vec::new();
        for _ in 0..200 {
            finished = writer.finished_slots();
            if !finished.is_empty() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert_eq!(finished, vec![1]);
        writer.stop();
        let written = std::fs::read(directory.join("dump-000009-copy_depth.raw")).unwrap();
        assert_eq!(written, vec![1, 2, 3, 4]);
        std::fs::remove_dir_all(directory).unwrap();
    }
}
