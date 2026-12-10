use ash::vk;
use std::sync::atomic::Ordering;
use std::time::Instant;

use crate::probe::*;
use crate::registry::*;
use crate::roles;
use crate::state::*;
use crate::stats::{stats, SHOWN_TOTAL};
use crate::swapchain::*;
use crate::sync::*;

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
        state.capture && state.dump_frames.contains(&state.frame)
    };
    if dump_now {
        dump_frame(queue, info);
    }
    {
        let mut state = lock();
        let analysis_started = Instant::now();
        if state.capture {
            state.write_frame_report();
        }
        if state.capture && state.roles.is_none() && !state.copy_disabled {
            if let Some((format, extent)) = swapchain_extent(&state, info) {
                let input = analysis_input(&state, extent, format);
                if let Some(found) = roles::identify(&input, extent.width, extent.height) {
                    let serial = |raw: u64| state.images.get(&raw).map(|image| image.serial).unwrap_or(0);
                    let line = format!(
                        "frame {}: roles velocity=img#{} depth=img#{} hudless=img#{}\n",
                        state.frame,
                        serial(found.velocity),
                        serial(found.depth),
                        serial(found.hudless),
                    );
                    state.append("layer.log", &line);
                    state.roles = Some(found);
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
            state.capture_frames.retain(|frame| *frame <= upcoming);
            state
                .capture_frames
                .extend(fresh.iter().copied().filter(|frame| *frame > upcoming));
            state.dump_frames = fresh;
        }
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
            && state.roles.is_none()
            && !state.copy_disabled
            && state.frame % analysis_spacing(state.analysis_attempts) == 60;
        if analyse {
            state.analysis_attempts += 1;
        }
        state.capture = state.capture_frames.contains(&state.frame) || analyse;
        CAPTURING.store(state.capture, Ordering::Relaxed);
        state.passes.clear();
        state.open_pass.clear();
        state.loose_dispatches = 0;
        if state.frame.is_multiple_of(600) && state.copy_count > 0 {
            let line = format!(
                "frame {}: copied {} frames, average cpu cost {} us\n",
                state.frame,
                state.copy_count,
                state.copy_nanos / state.copy_count as u128 / 1000,
            );
            state.append("layer.log", &line);
        }
        if state.frame.is_multiple_of(600) && PRESENT_ACTIVE.load(Ordering::Relaxed) {
            let counters = stats();
            let line = format!(
                "frame {}: present calls {} paired {} degraded {} direct {} no-generation {} pacer-plain {} acquire-failed {} acquire-waited {} next-type {} last-result {} reasons chain {} extended {} limited {} late {} backlog-waits {}\n",
                state.frame,
                counters.calls.load(Ordering::Relaxed),
                counters.paired.load(Ordering::Relaxed),
                counters.degraded.load(Ordering::Relaxed),
                counters.direct_not_eligible.load(Ordering::Relaxed),
                counters.no_generation.load(Ordering::Relaxed),
                counters.pacer_plain.load(Ordering::Relaxed),
                counters.acquire_failed.load(Ordering::Relaxed),
                counters.acquire_waited.load(Ordering::Relaxed),
                counters.first_next_type.load(Ordering::Relaxed),
                LAST_PRESENT.load(Ordering::Relaxed),
                counters.reason_chain.load(Ordering::Relaxed),
                counters.reason_extended.load(Ordering::Relaxed),
                counters.limited_frames.load(Ordering::Relaxed),
                counters.late_frames.load(Ordering::Relaxed),
                counters.backlog_waits.load(Ordering::Relaxed),
            );
            state.append("layer.log", &line);
        }
        if state.frame.is_multiple_of(600) {
            for (name, samples) in [
                ("real interval", &crate::timing::REAL_INTERVAL),
                ("shown interval", &crate::timing::SHOWN_INTERVAL),
                ("present hook cost", &crate::timing::HOOK_COST),
                ("present lateness", &crate::timing::LATENESS),
                ("limiter wait", &crate::timing::LIMITER_WAIT),
                ("backlog wait", &crate::timing::BACKLOG_WAIT),
                ("copy cost", &crate::timing::COPY_COST),
                ("generate cost", &crate::timing::GENERATE_COST),
                ("acquire wait", &crate::timing::ACQUIRE_WAIT),
            ] {
                if let Some(line) = crate::timing::report(name, samples) {
                    let line = format!("frame {}: {line}\n", state.frame);
                    state.append("layer.log", &line);
                }
            }
        }
        if state.frame.is_multiple_of(600) {
            if let Some(average) = state.generator.as_ref().and_then(|generator| generator.average_gpu()) {
                let line = format!(
                    "frame {}: generation gpu {:.3} ms average\n",
                    state.frame,
                    average.as_secs_f64() * 1000.0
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
