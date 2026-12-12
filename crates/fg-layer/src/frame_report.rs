use ash::vk;
use std::sync::atomic::Ordering;
use std::time::Instant;

use crate::dump::swapchain_extent;
use crate::probe::{analysis_input, dump_frame};
use crate::registry::CAPTURING;
use crate::roles;
use crate::state::lock;
use crate::sync::{LAST_PRESENT, PRESENT_ACTIVE};
use fg_core::paths::read_dump_frames;
use fg_core::stats::{stats, SHOWN_TOTAL};

const FAST_ANALYSIS_ATTEMPTS: u32 = 300;

/// Frames between role analysis attempts: often at first, rarely once many attempts found nothing.
fn analysis_spacing(attempts: u32) -> u64 {
    if attempts < FAST_ANALYSIS_ATTEMPTS {
        120
    } else {
        3000
    }
}

pub(crate) unsafe fn finish_frame(queue: vk::Queue, info: *const vk::PresentInfoKHR<'_>, analyse_roles: bool) {
    let dump_now = {
        let state = lock();
        state.analysis.capture && state.analysis.dump_frames.contains(&state.frame)
    };
    if dump_now {
        // SAFETY: the caller passes the queue and present info of the present being hooked, valid for this call.
        unsafe { dump_frame(queue, info) };
    }
    {
        let mut state = lock();
        let analysis_started = Instant::now();
        if state.analysis.capture {
            state.write_frame_report();
        }
        if state.analysis.capture && state.analysis.roles.is_none() && !state.copying.copy_disabled {
            // SAFETY: the caller's present info is valid for this call.
            let extent_info = unsafe { swapchain_extent(&state.devices.swapchains, info) };
            if let Some((format, extent)) = extent_info {
                let input = analysis_input(&state, extent, format);
                if let Some(found) = roles::identify(&input, extent.width, extent.height) {
                    let serial = |raw: u64| state.tracking.images.get(&raw).map(|image| image.serial).unwrap_or(0);
                    let line = format!(
                        "frame {}: roles velocity=img#{} depth=img#{} hudless=img#{}\n",
                        state.frame,
                        serial(found.velocity),
                        serial(found.depth),
                        serial(found.hudless),
                    );
                    state.append("layer.log", &line);
                    state.analysis.roles = Some(found);
                }
            }
            let line = format!(
                "analysis frame took {:.1} ms\n",
                analysis_started.elapsed().as_secs_f64() * 1000.0
            );
            state.append("layer.log", &line);
        }
        if state.frame.is_multiple_of(120) {
            let fresh = read_dump_frames();
            let upcoming = state.frame;
            state.analysis.capture_frames.retain(|frame| *frame <= upcoming);
            state
                .analysis
                .capture_frames
                .extend(fresh.iter().copied().filter(|frame| *frame > upcoming));
            state.analysis.dump_frames = fresh;
        }
        // SAFETY: the caller's queue and present info are valid for this call and the state lock is held.
        unsafe { crate::record_session::tick(&mut state.recording(), queue, info) };
        state.frame += 1;
        if state.frame.is_multiple_of(60) {
            let millis = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|elapsed| elapsed.as_millis())
                .unwrap_or(0);
            let line = format!(
                "counters frame={} shown={} ms={}\n",
                state.frame,
                SHOWN_TOTAL.load(Ordering::Relaxed),
                millis
            );
            state.append("counters.log", &line);
        }
        let analyse = analyse_roles
            && state.analysis.roles.is_none()
            && !state.copying.copy_disabled
            && state.frame % analysis_spacing(state.analysis.analysis_attempts) == 60;
        if analyse {
            state.analysis.analysis_attempts += 1;
        }
        state.analysis.capture = state.analysis.capture_frames.contains(&state.frame) || analyse;
        CAPTURING.store(state.analysis.capture, Ordering::Relaxed);
        state.analysis.passes.clear();
        state.analysis.open_pass.clear();
        state.analysis.loose_dispatches = 0;
        if state.frame.is_multiple_of(600) && state.copying.copy_count > 0 {
            let line = format!(
                "frame {}: copied {} frames, average cpu cost {} us\n",
                state.frame,
                state.copying.copy_count,
                state.copying.copy_nanos / u128::from(state.copying.copy_count) / 1000,
            );
            state.append("layer.log", &line);
        }
        if state.frame.is_multiple_of(600) && fg_core::timing::enabled() {
            if let Some(batch) = state
                .cadence
                .filler
                .as_mut()
                .and_then(fg_core::fill::Filler::take_trace)
            {
                let frame = state.frame;
                let for_summary = std::sync::Arc::clone(&batch);
                state.append_bytes_built("fill-trace.bin", move || batch.bytes());
                state.append_built("layer.log", move || format!("frame {frame}: {}", for_summary.summary()));
            }
        }
        if state.frame.is_multiple_of(600) && PRESENT_ACTIVE.load(Ordering::Relaxed) {
            let counters = stats();
            let load = |counter: &std::sync::atomic::AtomicU64| counter.load(Ordering::Relaxed);
            let values = [
                state.frame,
                load(&counters.calls),
                load(&counters.paired),
                load(&counters.degraded),
                load(&counters.direct_not_eligible),
                load(&counters.no_generation),
                load(&counters.pacer_plain),
                load(&counters.acquire_failed),
                counters.first_next_type.load(Ordering::Relaxed) as u64,
                LAST_PRESENT.load(Ordering::Relaxed) as u64,
                load(&counters.reason_chain),
                load(&counters.reason_extended),
                load(&counters.limited_frames),
                load(&counters.late_frames),
                load(&counters.backlog_waits),
                load(&counters.generation_skipped),
            ];
            state.append_built("layer.log", move || {
                format!(
                    "frame {}: present calls {} paired {} degraded {} direct {} no-generation {} pacer-plain {} acquire-failed {} next-type {} last-result {} reasons chain {} extended {} limited {} late {} backlog-waits {} generation-skipped {}\n",
                    values[0], values[1], values[2], values[3], values[4], values[5], values[6], values[7],
                    values[8] as i32, values[9] as i32, values[10], values[11], values[12], values[13], values[14], values[15],
                )
            });
        }
        if state.frame.is_multiple_of(600) && fg_core::timing::enabled() {
            let spent = fg_core::timing::spent_report(600);
            state.append_built("layer.log", spent);
            let series: [(&'static str, &dyn fg_core::timing::Window); 15] = [
                ("real interval", &fg_core::timing::REAL_INTERVAL),
                ("shown interval", &fg_core::timing::SHOWN_INTERVAL),
                ("present hook cost", &fg_core::timing::HOOK_COST),
                ("present lateness", &fg_core::timing::LATENESS),
                ("limiter wait", &fg_core::timing::LIMITER_WAIT),
                ("backlog wait", &fg_core::timing::BACKLOG_WAIT),
                ("copy cost", &fg_core::timing::COPY_COST),
                ("generate cost", &fg_core::timing::GENERATE_COST),
                ("acquire wait", &fg_core::timing::ACQUIRE_WAIT),
                ("generation fence wait", &fg_core::timing::FENCE_WAIT),
                ("state lock wait in barrier hook", &fg_core::timing::STATE_LOCK_WAIT),
                ("queue lock wait in game submit", &fg_core::timing::QUEUE_LOCK_WAIT),
                ("queue lock held by present hook", &fg_core::timing::QUEUE_HOLD_HOOK),
                ("queue lock held by presenter", &fg_core::timing::QUEUE_HOLD_PRESENTER),
                ("queue lock held by spare pool", &fg_core::timing::QUEUE_HOLD_POOL),
            ];
            for (name, samples) in series {
                if let Some(build) = fg_core::timing::report(name, state.frame, samples) {
                    state.append_built("layer.log", build);
                }
            }
        }
        if state.frame.is_multiple_of(600) {
            if let Some(average) = state
                .generation
                .generator
                .as_ref()
                .and_then(super::generate::Generator::average_gpu)
            {
                let line = format!(
                    "frame {}: generation gpu {:.3} ms per job, {:.3} ms per generated frame\n",
                    state.frame,
                    average.per_job.as_secs_f64() * 1000.0,
                    average.per_frame.as_secs_f64() * 1000.0
                );
                state.append("layer.log", &line);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn analysis_backs_off_instead_of_stopping() {
        assert_eq!(analysis_spacing(0), 120);
        assert_eq!(analysis_spacing(FAST_ANALYSIS_ATTEMPTS), 3000);
    }
}
