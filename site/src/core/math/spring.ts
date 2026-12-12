export interface SpringState {
  value: number;
  velocity: number;
}

const MAX_SUBSTEP_SECONDS = 1 / 120;
const REST_DISTANCE = 0.0015;
const REST_VELOCITY = 0.01;

/** Advances a damped spring toward `goal`. `zeta` of 1 is critical damping; below 1 it overshoots a little. */
export function stepSpring(from: SpringState, goal: number, seconds: number, omega: number, zeta: number): SpringState {
  const steps = Math.max(1, Math.ceil(seconds / MAX_SUBSTEP_SECONDS));
  const dt = seconds / steps;
  let { value, velocity } = from;
  for (let step = 0; step < steps; step += 1) {
    const acceleration = omega * omega * (goal - value) - 2 * zeta * omega * velocity;
    velocity += acceleration * dt;
    value += velocity * dt;
  }
  if (Math.abs(goal - value) < REST_DISTANCE && Math.abs(velocity) < REST_VELOCITY) return { value: goal, velocity: 0 };
  return { value, velocity };
}
