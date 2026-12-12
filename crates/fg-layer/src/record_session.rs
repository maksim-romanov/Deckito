//! One recording burst: arms from a trigger file, hands out ring slots to the copy stage,
//! passes finished slots to the writer thread and logs a summary with the frame-time impact.

use ash::vk;
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Instant;

use crate::output::Sink;
use crate::recorder::{self, Burst, Ring, SlotLayout, Start, Submitted, WriteFile, WriteJob, Writer, TARGETS};
use crate::registry::dispatch_key;
use crate::{dump, store};
use ash::vk::Handle;
use fg_core::timing::Samples;

pub(crate) static RECORDER_ACTIVE: AtomicBool = AtomicBool::new(false);
static ENABLED: AtomicBool = AtomicBool::new(false);

pub(crate) fn set_enabled(enabled: bool) {
    ENABLED.store(enabled, Ordering::Relaxed);
}

const TRIGGER_CHECK_FRAMES: u64 = 120;

pub(crate) struct Session {
    memory: Option<dump::RecordMemory>,
    writer: Option<Writer>,
    ring: Ring,
    layout: SlotLayout,
    formats: [vk::Format; TARGETS],
    extent: vk::Extent2D,
    directory: String,
    store_id: u64,
    start_frame: u64,
    count: u32,
    frames_seen: u32,
    recorded: u32,
    dropped: u32,
    aborted: Option<&'static str>,
    started: Instant,
    last_tick: Option<Instant>,
    slot_micros: Samples,
    before: Samples,
    during: Samples,
}

/// What a recording needs from the layer, borrowed field by field so no whole-state access is required.
pub(crate) struct Host<'a> {
    pub(crate) frame: u64,
    pub(crate) recorder: &'a mut Option<Session>,
    pub(crate) store: &'a mut Option<store::Store>,
    pub(crate) tools: &'a HashMap<usize, Arc<dump::Tools>>,
    pub(crate) swapchains: &'a HashMap<u64, (vk::Format, vk::Extent2D)>,
    pub(crate) output: &'a mut dyn Sink,
}

pub(crate) struct Granted {
    pub(crate) target: store::RecordTarget,
    pub(crate) slot: usize,
    pub(crate) frame: u64,
}

impl Session {
    fn closed(&self) -> bool {
        self.aborted.is_some() || self.frames_seen >= self.count
    }

    fn recording(&self, frame: u64) -> bool {
        frame >= self.start_frame && !self.closed()
    }
}

fn trigger_path() -> Option<String> {
    let home = std::env::var("HOME").ok()?;
    Some(format!("{home}/.config/deck-framegen/dump_burst"))
}

fn slot_count() -> usize {
    std::env::var("DECKFG_RECORD_SLOTS")
        .ok()
        .and_then(|text| text.trim().parse().ok())
        .filter(|count| *count > 0)
        .unwrap_or(recorder::DEFAULT_SLOTS)
}

fn texel_bytes(extent: vk::Extent2D, format: vk::Format) -> Option<u64> {
    Some(u64::from(extent.width) * u64::from(extent.height) * dump::texel_size(format)?)
}

/// Reads the trigger file once and, when it holds a valid burst, prepares the session.
unsafe fn arm(host: &mut Host<'_>, queue: vk::Queue, info: *const vk::PresentInfoKHR<'_>) {
    let Some(path) = trigger_path() else { return };
    let Ok(text) = std::fs::read_to_string(&path) else {
        return;
    };
    let _ = std::fs::remove_file(&path);
    let Some(burst) = recorder::parse_burst(&text) else {
        host.output.append(
            "layer.log",
            &format!("record: trigger ignored, cannot parse {text:?}\n"),
        );
        return;
    };
    // SAFETY: `info` is the caller's present info and `queue` its queue; `state` is the locked layer host.
    let prepared = unsafe { prepare(host, queue, info, burst) };
    let reason = match prepared {
        Ok(()) => return,
        Err(reason) => reason,
    };
    host.output
        .append("layer.log", &format!("record: not armed, {reason}\n"));
}

unsafe fn prepare(
    host: &mut Host<'_>,
    queue: vk::Queue,
    info: *const vk::PresentInfoKHR<'_>,
    burst: Burst,
) -> Result<(), String> {
    let tools = host
        .tools
        .get(&dispatch_key(queue.as_raw()))
        .cloned()
        .ok_or("no device tools")?;
    let (store_id, store_formats, extent) = {
        let store = host.store.as_ref().ok_or("the copy stage is not running yet")?;
        (store.id, store.formats, store.extent)
    };
    // SAFETY: `info` is the caller's valid present info; its swapchain array holds `swapchain_count` entries.
    let swapchain_extent_result = unsafe { dump::swapchain_extent(host.swapchains, info) };
    let (swapchain_format, swapchain_extent) = swapchain_extent_result.ok_or("no swapchain in the present")?;
    if swapchain_extent != extent {
        return Err("swapchain size differs from the copied inputs".into());
    }
    let formats = [store_formats[0], store_formats[1], store_formats[2], swapchain_format];
    let mut sizes = [0; TARGETS];
    for (size, format) in sizes.iter_mut().zip(formats) {
        *size = texel_bytes(extent, format).ok_or_else(|| format!("unsupported format {format:?}"))?;
    }
    let layout = recorder::slot_layout(sizes);
    let slots = slot_count();
    let directory = host.output.directory().ok_or("no output directory")?;
    if !crate::retention::has_room(std::path::Path::new(&directory)) {
        return Err("less than 5 GB free on the log disk".into());
    }
    let written = recorder::WRITTEN_BYTES.load(Ordering::Relaxed);
    let budget = crate::retention::DUMP_BYTES_LIMIT;
    let count = recorder::allowed_frames(burst.count.min(slots as u32), layout.total, written, budget);
    if count == 0 {
        return Err(format!(
            "dump budget used up: {} MB written of {} MB",
            written / 1_000_000,
            budget / 1_000_000
        ));
    }
    // SAFETY: `tools` holds the live device of this queue, and the dump budget checked above bounds the allocation.
    let memory = unsafe { dump::RecordMemory::new(&tools, slots, layout.total) }?;
    let writer = Writer::spawn(
        directory.clone(),
        memory.mapped(),
        memory.total_bytes(),
        memory.slot_bytes,
    );
    let start_frame = match burst.start {
        Start::At(frame) => frame,
        Start::Now => host.frame + recorder::ARM_LEAD_FRAMES,
    };
    let line = format!(
    "record: armed frames {start_frame}..+{count} slots={slots} slot_mb={:.1} budget_left_mb={} memory_flags={:#x}{}\n",
    layout.total as f64 / 1e6,
    budget.saturating_sub(written) / 1_000_000,
    memory.flags.as_raw(),
    if count < burst.count {
        " (count limited by the ring size or the dump budget)"
    } else {
        ""
    },
);
    host.output.append("layer.log", &line);
    *host.recorder = Some(Session {
        memory: Some(memory),
        writer: Some(writer),
        ring: Ring::new(slots),
        layout,
        formats,
        extent,
        directory,
        store_id,
        start_frame,
        count,
        frames_seen: 0,
        recorded: 0,
        dropped: 0,
        aborted: None,
        started: Instant::now(),
        last_tick: None,
        slot_micros: Samples::new(),
        before: Samples::new(),
        during: Samples::new(),
    });
    RECORDER_ACTIVE.store(true, Ordering::Relaxed);
    Ok(())
}

/// Called by the copy stage for every frame while a session exists. Returns where the copy
/// must also write this frame, or `None` when this frame is not recorded.
pub(crate) fn request(host: &mut Host<'_>, store_id: u64, swapchain: Option<vk::Image>) -> Option<Granted> {
    let frame = host.frame;
    let session = host.recorder.as_mut()?;
    if !session.recording(frame) {
        return None;
    }
    if session.store_id != store_id {
        session.aborted = Some("the copy stage was rebuilt");
        session.ring.reset();
        let line = recorder::gap_line(frame, "the copy stage was rebuilt, burst stopped");
        host.output.append("dump-gaps.txt", &line);
        return None;
    }
    if !session.writer.as_ref().is_some_and(super::recorder::Writer::is_ready) {
        session.start_frame = frame + 1;
        return None;
    }
    session.frames_seen += 1;
    let Some(slot) = session.ring.acquire() else {
        session.dropped += 1;
        let line = recorder::gap_line(frame, "no free slot");
        host.output.append("dump-gaps.txt", &line);
        return None;
    };
    let memory = session.memory.as_ref()?;
    let base = slot as u64 * memory.slot_bytes;
    let mut offsets = session.layout.offsets;
    for offset in &mut offsets {
        *offset += base;
    }
    Some(Granted {
        target: store::RecordTarget {
            buffer: memory.buffer(),
            offsets,
            swapchain,
        },
        slot,
        frame,
    })
}

pub(crate) fn submitted(host: &mut Host<'_>, granted: &Granted, store_slot: usize, generation: u64, cost_micros: u64) {
    let Some(session) = host.recorder.as_mut() else { return };
    session.recorded += 1;
    session.slot_micros.push(cost_micros);
    session.ring.submit(
        granted.slot,
        Submitted {
            frame: granted.frame,
            elapsed_ns: session.started.elapsed().as_nanos() as u64,
            store_slot,
            generation,
            swapchain: granted.target.swapchain.is_some(),
        },
    );
}

pub(crate) fn failed(host: &mut Host<'_>, granted: &Granted) {
    let Some(session) = host.recorder.as_mut() else { return };
    session.ring.release_reserved(granted.slot);
    session.dropped += 1;
    let line = recorder::gap_line(granted.frame, "the copy failed");
    host.output.append("dump-gaps.txt", &line);
}

/// Once per presented frame: frame-time sampling, completion of finished slots, the trigger
/// check and the end of the session.
pub(crate) unsafe fn tick(host: &mut Host<'_>, queue: vk::Queue, info: *const vk::PresentInfoKHR<'_>) {
    if host.recorder.is_none() {
        if host.frame.is_multiple_of(TRIGGER_CHECK_FRAMES) && ENABLED.load(Ordering::Relaxed) {
            // SAFETY: `tick`'s caller guarantees `info` is the present info of this present call on `queue`.
            unsafe { arm(host, queue, info) };
        }
        return;
    }
    let Some(tools) = host.tools.get(&dispatch_key(queue.as_raw())).cloned() else {
        return;
    };
    let frame = host.frame;
    let mut index_text = String::new();
    let finished = {
        let Some(session) = host.recorder.as_mut() else { return };
        sample_frame_time(session, frame);
        let store = host.store.as_mut().filter(|store| store.id == session.store_id);
        if store.is_none() && session.aborted.is_none() {
            session.aborted = Some("the copy stage stopped");
            session.ring.reset();
        }
        if let Some(store) = store {
            // SAFETY: `tools.device` is the live device that owns this store's fences and queries.
            unsafe { store.refresh_completion(&tools.device) };
            let completed = session
                .ring
                .take_completed(|entry| store.completed_generation(entry.store_slot) >= entry.generation);
            for (slot, entry) in completed {
                // SAFETY: the slot's copy is complete (checked by `take_completed`) and the memory is owned by `session`.
                unsafe { hand_to_writer(session, &tools.device, slot, entry, &mut index_text) };
            }
        }
        if let Some(writer) = session.writer.as_ref() {
            for slot in writer.finished_slots() {
                session.ring.finish_writing(slot);
            }
        }
        session.closed() && session.ring.is_idle()
    };
    if !index_text.is_empty() {
        host.output.append("dump-index.txt", &index_text);
    }
    if finished {
        // SAFETY: the session is closed and idle, so no copy or writer job still uses its memory.
        unsafe { finish(host, &tools.device) };
    }
}

fn sample_frame_time(session: &mut Session, frame: u64) {
    let now = Instant::now();
    let Some(last) = session.last_tick.replace(now) else {
        return;
    };
    let micros = now.duration_since(last).as_micros() as u64;
    if session.recording(frame) {
        session.during.push(micros);
    } else if session.frames_seen == 0 {
        session.before.push(micros);
    }
}

unsafe fn hand_to_writer(
    session: &mut Session,
    device: &ash::Device,
    slot: usize,
    entry: Submitted,
    index_text: &mut String,
) {
    let (Some(memory), Some(writer)) = (session.memory.as_ref(), session.writer.as_ref()) else {
        session.ring.finish_writing(slot);
        return;
    };
    // SAFETY: `device` owns `memory` and the slot index came from the ring, so it is in range.
    unsafe { memory.invalidate(device, slot) };
    let mut files = Vec::new();
    for target in 0..TARGETS {
        if target == TARGETS - 1 && !entry.swapchain {
            continue;
        }
        files.push(WriteFile {
            target,
            offset: session.layout.offsets[target],
            len: session.layout.sizes[target],
        });
        index_text.push_str(&recorder::index_line(
            entry.frame,
            target,
            session.formats[target],
            session.extent.width,
            session.extent.height,
            entry.elapsed_ns,
        ));
    }
    let job = WriteJob {
        slot,
        frame: entry.frame,
        files,
    };
    if !writer.submit(job) {
        session.ring.finish_writing(slot);
    }
}

unsafe fn finish(host: &mut Host<'_>, device: &ash::Device) {
    let Some(mut session) = host.recorder.take() else {
        return;
    };
    RECORDER_ACTIVE.store(false, Ordering::Relaxed);
    if let Some(writer) = session.writer.take() {
        writer.stop();
    }
    let flags = session.memory.as_ref().map_or(0, |memory| memory.flags.as_raw());
    if let Some(memory) = session.memory.take() {
        // SAFETY: the writer is stopped above and the ring is idle, so nothing reads or writes the mapped memory.
        unsafe { memory.destroy(device) };
    }
    let describe = |name: &str, samples: &mut Samples| match samples.take_summary() {
        Some(summary) => format!(
            "{name}_ms_p50={:.1} {name}_ms_p99={:.1}",
            f64::from(summary.p50) / 1000.0,
            f64::from(summary.p99) / 1000.0
        ),
        None => format!("{name}_ms=none"),
    };
    let slot_cost = match session.slot_micros.take_summary() {
        Some(summary) => format!("copy_cpu_us_p50={} max={}", summary.p50, summary.max),
        None => "copy_cpu_us=none".to_string(),
    };
    let line = format!(
        "record-summary frames={} dropped={} {slot_cost} {} {} memory_flags={flags:#x} directory={}{}\n",
        session.recorded,
        session.dropped,
        describe("before", &mut session.before),
        describe("during", &mut session.during),
        session.directory,
        session
            .aborted
            .map(|reason| format!(" stopped: {reason}"))
            .unwrap_or_default(),
    );
    host.output.append("layer.log", &line);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Default)]
    struct Lines(Vec<(String, String)>);

    impl Sink for Lines {
        fn directory(&mut self) -> Option<String> {
            Some("out".into())
        }

        fn append(&mut self, file: &str, text: &str) {
            self.0.push((file.into(), text.into()));
        }
    }

    fn session(store_id: u64) -> Session {
        Session {
            memory: None,
            writer: None,
            ring: Ring::new(4),
            layout: recorder::slot_layout([4096; TARGETS]),
            formats: [vk::Format::UNDEFINED; TARGETS],
            extent: vk::Extent2D { width: 8, height: 8 },
            directory: "out".into(),
            store_id,
            start_frame: 0,
            count: 3,
            frames_seen: 0,
            recorded: 0,
            dropped: 0,
            aborted: None,
            started: Instant::now(),
            last_tick: None,
            slot_micros: Samples::new(),
            before: Samples::new(),
            during: Samples::new(),
        }
    }

    fn with_host<R>(
        recorder: &mut Option<Session>,
        lines: &mut Lines,
        frame: u64,
        run: impl FnOnce(&mut Host<'_>) -> R,
    ) -> R {
        let (tools, swapchains) = (HashMap::new(), HashMap::new());
        let mut store = None;
        let mut host = Host {
            frame,
            recorder,
            store: &mut store,
            tools: &tools,
            swapchains: &swapchains,
            output: lines,
        };
        run(&mut host)
    }

    #[test]
    fn nothing_is_granted_without_a_session() {
        let (mut recorder, mut lines) = (None, Lines::default());
        let granted = with_host(&mut recorder, &mut lines, 10, |host| request(host, 1, None));
        assert!(granted.is_none());
        assert!(lines.0.is_empty());
    }

    #[test]
    fn a_rebuilt_copy_stage_stops_the_burst_and_logs_the_gap() {
        let (mut recorder, mut lines) = (Some(session(1)), Lines::default());
        let granted = with_host(&mut recorder, &mut lines, 10, |host| request(host, 2, None));
        assert!(granted.is_none());
        assert_eq!(recorder.as_ref().unwrap().aborted, Some("the copy stage was rebuilt"));
        assert_eq!(lines.0.len(), 1);
        assert_eq!(lines.0[0].0, "dump-gaps.txt");
        assert!(lines.0[0].1.contains("the copy stage was rebuilt"));
    }

    #[test]
    fn a_session_whose_writer_is_not_ready_waits_a_frame() {
        let (mut recorder, mut lines) = (Some(session(1)), Lines::default());
        let granted = with_host(&mut recorder, &mut lines, 10, |host| request(host, 1, None));
        assert!(granted.is_none());
        assert_eq!(recorder.as_ref().unwrap().start_frame, 11);
        assert!(lines.0.is_empty());
    }
}
