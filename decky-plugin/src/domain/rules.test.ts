import { describe, expect, it } from "vitest";
import {
  addedFps,
  evenRhythm,
  imagesNeeded,
  manualLabel,
  modeLine,
  notchFromTarget,
  realLimitMax,
  restartNeeded,
  targetFromNotch,
} from "./rules";
import type { State } from "./state";

const state = (patch: Partial<State> = {}): State => ({
  state: "supported",
  game: "Game",
  factor: 2,
  auto: false,
  exact_fill: false,
  target_fps: 60,
  real_limit: 30,
  overlay: false,
  real_fps: 30,
  shown_fps: 90,
  hook_ms: null,
  lost_percent: null,
  started_factor: null,
  auto_level: null,
  layer_installed: true,
  ...patch,
});

describe("labels and limits", () => {
  it("names the manual factors", () => {
    expect(manualLabel(0)).toBe("Off");
    expect(manualLabel(3)).toBe("3x");
  });

  it("lets 3x run the game at 30 real frames and the others at 45", () => {
    expect(realLimitMax(3)).toBe(30);
    expect(realLimitMax(2)).toBe(45);
  });

  it("maps notches to target frame rates and back", () => {
    expect(targetFromNotch(0)).toBe(30);
    expect(targetFromNotch(3)).toBe(45);
    expect(notchFromTarget(90)).toBe(12);
    expect(notchFromTarget(targetFromNotch(7))).toBe(7);
  });

  it("calls a target even when it divides the 90 Hz display", () => {
    expect([30, 45, 90].every(evenRhythm)).toBe(true);
    expect(evenRhythm(60)).toBe(false);
  });
});

describe("restart", () => {
  it("needs three images in auto mode and the factor otherwise", () => {
    expect(imagesNeeded(state({ auto: true }))).toBe(3);
    expect(imagesNeeded(state({ factor: 2 }))).toBe(2);
  });

  it("asks for a restart only when more images are needed than the game started with", () => {
    expect(restartNeeded(state({ started_factor: null }))).toBe(false);
    expect(restartNeeded(state({ factor: 3, started_factor: 2 }))).toBe(true);
    expect(restartNeeded(state({ factor: 2, started_factor: 3 }))).toBe(false);
  });
});

describe("mode line", () => {
  it("shows the manual factor", () => {
    expect(modeLine(state({ factor: 0 }))).toBe("Off");
  });

  it("describes every auto situation", () => {
    expect(modeLine(state({ auto: true, exact_fill: true, target_fps: 75 }))).toBe(
      "Auto · fills up to 75 FPS",
    );
    expect(modeLine(state({ auto: true, auto_level: null }))).toBe("Auto · starting");
    expect(modeLine(state({ auto: true, auto_level: 0 }))).toBe("Auto · game is fast enough");
    expect(modeLine(state({ auto: true, auto_level: 2 }))).toBe("Auto · 3x");
  });
});

describe("added frame rate", () => {
  it("is the shown minus the real rate, never negative, and unknown without both", () => {
    expect(addedFps(state({ real_fps: 30, shown_fps: 89.6 }))).toBe(60);
    expect(addedFps(state({ real_fps: 40, shown_fps: 30 }))).toBe(0);
    expect(addedFps(state({ real_fps: null }))).toBeNull();
  });
});
