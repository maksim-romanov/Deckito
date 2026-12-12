import { describe, expect, it } from "vitest";
import { stepSpring } from "./spring";

const run = (zeta: number, seconds: number): { peak: number; end: number } => {
  let state = { value: 0, velocity: 0 };
  let peak = 0;
  for (let time = 0; time < seconds; time += 1 / 60) {
    state = stepSpring(state, 1, 1 / 60, 14, zeta);
    peak = Math.max(peak, state.value);
  }
  return { peak, end: state.value };
};

describe("stepSpring", () => {
  it("settles exactly on the goal", () => {
    expect(run(1, 2).end).toBe(1);
  });

  it("does not overshoot when critically damped", () => {
    expect(run(1, 2).peak).toBeLessThanOrEqual(1);
  });

  it("overshoots a little when under-damped", () => {
    const { peak } = run(0.6, 2);
    expect(peak).toBeGreaterThan(1.02);
    expect(peak).toBeLessThan(1.2);
  });

  it("gives the same result for one long step and several short ones", () => {
    const long = stepSpring({ value: 0, velocity: 0 }, 1, 0.1, 14, 1);
    let short = { value: 0, velocity: 0 };
    for (let step = 0; step < 10; step += 1) short = stepSpring(short, 1, 0.01, 14, 1);
    expect(long.value).toBeCloseTo(short.value, 1);
  });
});
