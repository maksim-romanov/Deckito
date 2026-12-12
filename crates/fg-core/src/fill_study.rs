//! Compares frame placements on synthetic stress traces and scores what a 90 Hz panel would show.
//! Run: `cargo test -p fg-layer fill_study -- --nocapture`

use std::time::{Duration, Instant};

use crate::fill::FillPlanner;
use crate::pacing::{Factor, Pacer};

const SLOT_MS: f64 = 1000.0 / 90.0;
const WARM_UP: usize = 60;

struct Item {
    present_ms: f64,
    content_ms: f64,
    real: bool,
    nearest_real_ms: f64,
}

struct Trace {
    name: &'static str,
    arrivals_ms: Vec<f64>,
}

fn noise(seed: &mut u64) -> f64 {
    *seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
    ((*seed >> 33) as f64 / (1u64 << 31) as f64 - 0.5) * 2.0
}

fn build(name: &'static str, seed: u64, interval_at: impl Fn(usize, &mut u64) -> f64) -> Trace {
    let mut seed = seed;
    let mut at = 0.0;
    let arrivals_ms = (0..1500)
        .map(|index| {
            let interval = interval_at(index, &mut seed);
            at += interval + noise(&mut seed) * 2.5;
            at
        })
        .collect();
    Trace { name, arrivals_ms }
}

fn traces() -> Vec<Trace> {
    vec![
        build("steady 30", 1, |_, _| 33.3),
        build(
            "dips to 24",
            2,
            |index, _| if (index / 90) % 4 == 3 { 41.7 } else { 33.3 },
        ),
        build(
            "30/27 saw",
            3,
            |index, _| if (index / 60) % 2 == 1 { 37.0 } else { 33.3 },
        ),
        build("spikes 60-90", 4, |_, seed| {
            if noise(seed) > 0.9 {
                60.0 + noise(seed).abs() * 30.0
            } else {
                33.3
            }
        }),
        build("stress 20-30", 5, |index, _| {
            let wave = ((index as f64) / 40.0).sin();
            33.3 + (wave + 1.0) * 8.0 + if index % 97 < 4 { 25.0 } else { 0.0 }
        }),
    ]
}

fn instants() -> (Instant, impl Fn(f64) -> Instant) {
    let start = Instant::now();
    (start, move |ms: f64| start + Duration::from_secs_f64(ms / 1000.0))
}

fn from_schedule(
    items: &mut Vec<Item>,
    schedule: &crate::pacing::Schedule,
    start: Instant,
    arrival_ms: f64,
    previous_ms: f64,
) {
    let ms = |time: Instant| time.duration_since(start).as_secs_f64() * 1000.0;
    let elapsed_ms = arrival_ms - previous_ms;
    for position in 0..schedule.generated {
        let content_ms = previous_ms + f64::from(schedule.t[position]) * elapsed_ms;
        items.push(Item {
            present_ms: ms(schedule.generated_at[position]),
            content_ms,
            real: false,
            nearest_real_ms: (content_ms - previous_ms).min(arrival_ms - content_ms),
        });
    }
    match schedule.replace_real {
        Some(t) => {
            let content_ms = previous_ms + f64::from(t) * elapsed_ms;
            items.push(Item {
                present_ms: ms(schedule.real_at),
                content_ms,
                real: false,
                nearest_real_ms: (content_ms - previous_ms).min(arrival_ms - content_ms),
            });
        }
        None => items.push(Item {
            present_ms: ms(schedule.real_at),
            content_ms: arrival_ms,
            real: true,
            nearest_real_ms: 0.0,
        }),
    }
}

fn fixed_three(trace: &Trace) -> (Vec<Item>, f64) {
    let (start, at) = instants();
    let mut pacer = Pacer::new(Duration::from_millis(8), Duration::from_millis(100));
    let mut items = Vec::new();
    let mut delays = Vec::new();
    for (index, arrival_ms) in trace.arrivals_ms.iter().enumerate() {
        let schedule = pacer.on_real_frame(at(*arrival_ms), Factor::new(2).unwrap());
        if index >= WARM_UP {
            from_schedule(&mut items, &schedule, start, *arrival_ms, trace.arrivals_ms[index - 1]);
            delays.push(items.last().unwrap().present_ms - arrival_ms);
        }
    }
    (items, median(delays))
}

fn even_planner(trace: &Trace) -> (Vec<Item>, f64) {
    even_tuned(trace, crate::even::EvenTuning::default())
}

fn even_tuned(trace: &Trace, tuning: crate::even::EvenTuning) -> (Vec<Item>, f64) {
    let (start, at) = instants();
    let slot = Duration::from_secs_f64(SLOT_MS / 1000.0);
    let mut planner = crate::even::EvenPlanner::tuned(Duration::from_millis(8), Duration::from_millis(200), tuning);
    let mut items = Vec::new();
    let mut delays = Vec::new();
    for (index, arrival_ms) in trace.arrivals_ms.iter().enumerate() {
        let schedule = planner.on_real_frame(at(*arrival_ms), slot);
        if index >= WARM_UP {
            let before = items.len();
            from_schedule(&mut items, &schedule, start, *arrival_ms, trace.arrivals_ms[index - 1]);
            if schedule.replace_real.is_none() {
                delays.push(items[before..].last().unwrap().present_ms - arrival_ms);
            }
        }
    }
    let delay = if delays.is_empty() { 0.0 } else { median(delays) };
    (items, delay)
}

fn fill(trace: &Trace) -> (Vec<Item>, f64) {
    let (start, at) = instants();
    let slot = Duration::from_secs_f64(SLOT_MS / 1000.0);
    let mut planner = FillPlanner::new(Duration::from_millis(8), Duration::from_millis(200));
    let mut items = Vec::new();
    let mut delays = Vec::new();
    for (index, arrival_ms) in trace.arrivals_ms.iter().enumerate() {
        let schedule = planner.on_real_frame(at(*arrival_ms), slot);
        if index >= WARM_UP {
            from_schedule(&mut items, &schedule, start, *arrival_ms, trace.arrivals_ms[index - 1]);
            delays.push(items.last().unwrap().present_ms - arrival_ms);
        }
    }
    (items, median(delays))
}

fn even(trace: &Trace, delay_ms: f64, snap_ms: f64, most_generated: usize) -> (Vec<Item>, f64) {
    let mut content_ms = trace.arrivals_ms[WARM_UP - 1];
    let mut items = Vec::new();
    for index in WARM_UP..trace.arrivals_ms.len() {
        let (previous_ms, arrival_ms) = (trace.arrivals_ms[index - 1], trace.arrivals_ms[index]);
        let mut slots = Vec::new();
        while content_ms + SLOT_MS <= arrival_ms + snap_ms {
            content_ms += SLOT_MS;
            slots.push(content_ms);
        }
        if slots.len() > most_generated + 1 {
            let last = *slots.last().unwrap();
            let generated = slots.len() - 1;
            let picked: Vec<f64> = (0..most_generated)
                .map(|pick| slots[(pick * generated) / most_generated.max(1)])
                .collect();
            slots = picked;
            slots.push(last);
        }
        for slot in slots {
            let real = (arrival_ms - slot).abs() < snap_ms;
            items.push(Item {
                present_ms: (slot + delay_ms).max(arrival_ms + 6.0),
                content_ms: if real { arrival_ms } else { slot },
                real,
                nearest_real_ms: if real {
                    0.0
                } else {
                    (slot - previous_ms).min(arrival_ms - slot).max(0.0)
                },
            });
        }
    }
    (items, delay_ms)
}

fn median(mut values: Vec<f64>) -> f64 {
    values.sort_by(f64::total_cmp);
    values[values.len() / 2]
}

fn percentile(values: &mut [f64], fraction: f64) -> f64 {
    values.sort_by(f64::total_cmp);
    values[((values.len() - 1) as f64 * fraction).round() as usize]
}

struct Score {
    repeats: f64,
    skipped: f64,
    judder_over_4: f64,
    step_p95: f64,
    real_share: f64,
    artifact_ms: f64,
}

fn score(items: &[Item]) -> Score {
    let first = items.first().unwrap().present_ms.ceil();
    let last = items.last().unwrap().present_ms;
    let blanks = ((last - first) / SLOT_MS) as usize;
    let mut shown_index = Vec::with_capacity(blanks);
    let mut cursor = 0;
    for blank in 0..blanks {
        let at = first + blank as f64 * SLOT_MS;
        while cursor + 1 < items.len() && items[cursor + 1].present_ms <= at {
            cursor += 1;
        }
        shown_index.push(cursor);
    }
    let repeats = shown_index.windows(2).filter(|pair| pair[0] == pair[1]).count();
    let mut seen = vec![false; items.len()];
    for index in &shown_index {
        seen[*index] = true;
    }
    let skipped = seen.iter().filter(|seen| !**seen).count();
    let steps: Vec<f64> = shown_index
        .windows(2)
        .map(|pair| (items[pair[1]].content_ms - items[pair[0]].content_ms - SLOT_MS).abs())
        .collect();
    let over = steps.iter().filter(|step| **step > 4.0).count();
    let mut sorted = steps.clone();
    let shown: Vec<&Item> = shown_index.iter().map(|index| &items[*index]).collect();
    Score {
        repeats: 100.0 * repeats as f64 / blanks as f64,
        skipped: 100.0 * skipped as f64 / items.len() as f64,
        judder_over_4: 100.0 * over as f64 / steps.len() as f64,
        step_p95: percentile(&mut sorted, 0.95),
        real_share: 100.0 * shown.iter().filter(|item| item.real).count() as f64 / shown.len() as f64,
        artifact_ms: shown.iter().map(|item| item.nearest_real_ms).sum::<f64>() / shown.len() as f64,
    }
}

fn row(trace: &str, planner: &str, items: &[Item], delay_ms: f64) {
    let score = score(items);
    println!(
        "{trace:<13} {planner:<14} repeats {:4.1}%  skipped {:4.1}%  judder>4ms {:4.1}%  step p95 {:4.1} ms  real {:4.1}%  dist {:4.1} ms  delay {delay_ms:4.1} ms",
        score.repeats, score.skipped, score.judder_over_4, score.step_p95, score.real_share, score.artifact_ms,
    );
}

#[test]
fn what_a_90_hz_panel_shows_for_each_placement() {
    for trace in &traces() {
        let (items, delay) = fixed_three(trace);
        row(trace.name, "fixed x3", &items, delay);
        let (items, delay) = fill(trace);
        row(trace.name, "fill up to x4", &items, delay);
        let (items, delay) = even_planner(trace);
        row(trace.name, "even planner", &items, delay);
        for (delay_ms, snap_ms, most) in [(50.0, 1.5, 3), (50.0, 1.5, 6), (100.0, 1.5, 6)] {
            let (items, delay) = even(trace, delay_ms, snap_ms, most);
            row(
                trace.name,
                &format!("even{delay_ms:.0} s{snap_ms:.1} g{most}"),
                &items,
                delay,
            );
        }
        println!();
    }
}

#[derive(Clone, Copy, Debug)]
struct Params {
    latency_up: f64,
    latency_down: f64,
    margin: f64,
    snap: f64,
    phase_pull: f64,
    most_generated: usize,
}

fn adaptive(trace: &Trace, params: Params) -> (Vec<Item>, f64) {
    let mut clock = trace.arrivals_ms[WARM_UP - 1];
    let mut latency = 30.0;
    let mut items = Vec::new();
    let mut delays = Vec::new();
    for index in WARM_UP..trace.arrivals_ms.len() {
        let (previous_ms, arrival_ms) = (trace.arrivals_ms[index - 1], trace.arrivals_ms[index]);
        let mut slots = Vec::new();
        let mut at = clock;
        while at + SLOT_MS <= arrival_ms + params.snap {
            at += SLOT_MS;
            slots.push(at);
        }
        let Some(first) = slots.first().copied() else { continue };
        let generated = slots.len() - 1;
        if generated > params.most_generated {
            let last = *slots.last().unwrap();
            let mut picked: Vec<f64> = (0..params.most_generated)
                .map(|pick| slots[(pick * generated) / params.most_generated])
                .collect();
            picked.push(last);
            slots = picked;
        }
        let error = arrival_ms - at;
        let error = if error > SLOT_MS / 2.0 { error - SLOT_MS } else { error };
        clock = at + error.clamp(-params.phase_pull, params.phase_pull);
        let target = arrival_ms + 6.0 - first + params.margin;
        for slot in slots {
            let step = if target > latency {
                (target - latency).min(params.latency_up)
            } else {
                (target - latency).max(-params.latency_down)
            };
            latency += step;
            let real = (arrival_ms - slot).abs() < params.snap;
            let present_ms = (slot + latency).max(arrival_ms + 6.0);
            if real {
                delays.push(present_ms - arrival_ms);
            }
            items.push(Item {
                present_ms,
                content_ms: if real { arrival_ms } else { slot },
                real,
                nearest_real_ms: if real {
                    0.0
                } else {
                    (slot - previous_ms).min(arrival_ms - slot).max(0.0)
                },
            });
        }
    }
    let delay = if delays.is_empty() { 0.0 } else { median(delays) };
    (items, delay)
}

fn score_traces(traces: &[Trace], params: Params) -> ([Score; 5], [f64; 5]) {
    let mut scores = Vec::new();
    let mut delays = Vec::new();
    for trace in traces {
        let (items, delay) = adaptive(trace, params);
        scores.push(score(&items));
        delays.push(delay);
    }
    (scores.try_into().ok().unwrap(), delays.try_into().unwrap())
}

#[test]
fn scan_the_adaptive_placement() {
    let all = traces();
    let mut rows: Vec<(Params, [Score; 5], [f64; 5])> = Vec::new();
    for latency_up in [1.5, 3.0, 6.0] {
        for latency_down in [0.25, 0.5, 1.0] {
            for margin in [0.0, 2.0, 5.0] {
                for snap in [1.5, 3.0] {
                    for phase_pull in [0.0, 0.5, 1.5] {
                        let params = Params {
                            latency_up,
                            latency_down,
                            margin,
                            snap,
                            phase_pull,
                            most_generated: 6,
                        };
                        let (scores, delays) = score_traces(&all, params);
                        rows.push((params, scores, delays));
                    }
                }
            }
        }
    }
    let stability = |scores: &[Score; 5]| scores.iter().map(|score| score.repeats + score.skipped).sum::<f64>() / 5.0;
    let judder = |scores: &[Score; 5]| scores.iter().map(|score| score.judder_over_4).sum::<f64>() / 5.0;
    rows.sort_by(|a, b| (stability(&a.1) + judder(&a.1)).total_cmp(&(stability(&b.1) + judder(&b.1))));
    println!("best by repeats+judder over the five traces (steady 30 delay, stress delay, steady real share):");
    let mut seen_delays = Vec::new();
    for (params, scores, delays) in rows.iter().take(400) {
        let key = (delays[0] / 2.0).round() as i64;
        if seen_delays.contains(&key) {
            continue;
        }
        seen_delays.push(key);
        println!(
            "{params:?} -> repeats+skipped {:4.1}% judder {:4.1}%  steady delay {:4.1} ms stress delay {:4.1} ms  real(steady) {:4.1}%  real(stress) {:4.1}%",
            stability(scores),
            judder(scores),
            delays[0],
            delays[4],
            scores[0].real_share,
            scores[4].real_share,
        );
        if seen_delays.len() >= 8 {
            break;
        }
    }
    let baseline = |name: &str, plan: &dyn Fn(&Trace) -> (Vec<Item>, f64)| {
        let mut scores = Vec::new();
        let mut delays = Vec::new();
        for trace in &all {
            let (items, delay) = plan(trace);
            scores.push(score(&items));
            delays.push(delay);
        }
        let scores: [Score; 5] = scores.try_into().ok().unwrap();
        println!(
            "{name:<16} repeats+skipped {:4.1}% judder {:4.1}%  steady delay {:4.1} ms stress delay {:4.1} ms  real(steady) {:4.1}%  real(stress) {:4.1}%",
            stability(&scores), judder(&scores), delays[0], delays[4], scores[0].real_share, scores[4].real_share,
        );
    };
    baseline("fixed x3", &fixed_three);
    baseline("fill up to x4", &fill);
}

#[test]
fn the_candidates_on_a_real_arrival_trace() {
    let Ok(path) = std::env::var("FILL_TRACE") else { return };
    let text = std::fs::read_to_string(path).unwrap();
    let arrivals_ms: Vec<f64> = text
        .lines()
        .skip(1)
        .filter_map(|line| line.split(',').next()?.parse::<f64>().ok())
        .map(|micros| micros / 1000.0)
        .collect();
    let candidates = [
        (
            "A stable",
            Params {
                latency_up: 6.0,
                latency_down: 0.25,
                margin: 2.0,
                snap: 1.5,
                phase_pull: 0.0,
                most_generated: 6,
            },
        ),
        (
            "B balanced",
            Params {
                latency_up: 6.0,
                latency_down: 0.25,
                margin: 0.0,
                snap: 3.0,
                phase_pull: 0.0,
                most_generated: 6,
            },
        ),
        (
            "C keep quality",
            Params {
                latency_up: 6.0,
                latency_down: 0.25,
                margin: 0.0,
                snap: 3.0,
                phase_pull: 1.5,
                most_generated: 6,
            },
        ),
    ];
    let slice = |range: std::ops::Range<usize>| Trace {
        name: "real",
        arrivals_ms: arrivals_ms[range].to_vec(),
    };
    let whole = slice(0..arrivals_ms.len());
    println!("real trace: {} frames", arrivals_ms.len());
    let (items, delay) = fixed_three(&whole);
    row("real", "fixed x3", &items, delay);
    let (items, delay) = fill(&whole);
    row("real", "fill up to x4", &items, delay);
    let (items, delay) = even_planner(&whole);
    row("real", "even planner", &items, delay);
    for (name, params) in candidates {
        let (items, delay) = adaptive(&whole, params);
        row("real", name, &items, delay);
    }
}

#[test]
fn the_cap_of_three_generated_frames() {
    let base = Params {
        latency_up: 6.0,
        latency_down: 0.25,
        margin: 0.0,
        snap: 3.0,
        phase_pull: 0.0,
        most_generated: 6,
    };
    let mut all = traces();
    if let Ok(path) = std::env::var("FILL_TRACE") {
        let text = std::fs::read_to_string(path).unwrap();
        let arrivals_ms = text
            .lines()
            .skip(1)
            .filter_map(|line| line.split(',').next()?.parse::<f64>().ok())
            .map(|micros| micros / 1000.0)
            .collect();
        all.push(Trace {
            name: "real",
            arrivals_ms,
        });
    }
    for trace in &all {
        for snap in [3.0, 4.5, 5.55] {
            let (items, delay) = adaptive(
                trace,
                Params {
                    most_generated: 3,
                    snap,
                    ..base
                },
            );
            row(trace.name, &format!("B snap {snap}"), &items, delay);
        }
    }
}

#[test]
fn how_often_the_real_frame_is_replaced() {
    let Ok(path) = std::env::var("FILL_TRACE") else { return };
    let text = std::fs::read_to_string(path).unwrap();
    let arrivals: Vec<f64> = text
        .lines()
        .skip(1)
        .filter_map(|line| line.split(',').next()?.parse::<f64>().ok())
        .map(|micros| micros / 1000.0)
        .collect();
    let (start, at) = instants();
    let slot = Duration::from_secs_f64(SLOT_MS / 1000.0);
    let mut planner = crate::even::EvenPlanner::new(Duration::from_millis(8), Duration::from_millis(200));
    let (mut replaced, mut total, mut plain) = (0, 0, 0);
    let mut counts = [0usize; 5];
    for (index, arrival_ms) in arrivals.iter().enumerate() {
        let schedule = planner.on_real_frame(at(*arrival_ms), slot);
        if index < WARM_UP {
            continue;
        }
        total += 1;
        replaced += usize::from(schedule.replace_real.is_some());
        plain += usize::from(schedule.generated == 0 && schedule.replace_real.is_none());
        counts[schedule.generated] += 1;
    }
    let _ = start;
    println!("pairs {total} replaced {replaced} plain {plain} generated 0/1/2/3 {counts:?}");
}

#[test]
fn what_replacing_the_real_frame_buys() {
    let Ok(path) = std::env::var("FILL_TRACE") else { return };
    let text = std::fs::read_to_string(path).unwrap();
    let all: Vec<f64> = text
        .lines()
        .skip(1)
        .filter_map(|line| line.split(',').next()?.parse::<f64>().ok())
        .map(|micros| micros / 1000.0)
        .collect();
    let range = std::env::var("FILL_RANGE").unwrap_or_default();
    let (from, to) = range
        .split_once(':')
        .and_then(|(from, to)| Some((from.parse().ok()?, to.parse().ok()?)))
        .unwrap_or((0, all.len()));
    let trace = Trace {
        name: "real",
        arrivals_ms: all[from..to.min(all.len())].to_vec(),
    };
    for snap_ms in [1.5, 2.0, 3.0] {
        for phase_pull_ms in [0.5, 1.0] {
            for latency_down_ms in [0.1, 0.25] {
                let (items, delay) = even_tuned(
                    &trace,
                    crate::even::EvenTuning {
                        snap_ms,
                        phase_pull_ms,
                        latency_down_ms,
                    },
                );
                print!("snap {snap_ms:.1} pull {phase_pull_ms:.0} down {latency_down_ms:.2}  ");
                row(trace.name, "even", &items, delay);
            }
        }
    }
}
