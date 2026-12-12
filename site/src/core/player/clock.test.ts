import { describe, expect, it } from "vitest";
import { makeScene } from "../model/fixtures";
import { PlaybackClock } from "./clock";

describe("PlaybackClock", () => {
  it("stands still while paused", () => {
    const clock = new PlaybackClock(makeScene(31));
    clock.advance(1);
    expect(clock.seconds).toBe(0);
  });

  it("advances at the playback speed", () => {
    const clock = new PlaybackClock(makeScene(31));
    clock.playing = true;
    clock.speed = 0.25;
    clock.advance(0.4);
    expect(clock.seconds).toBeCloseTo(0.1);
    expect(clock.tick).toBe(9);
  });

  it("loops at the end of the clip", () => {
    const clock = new PlaybackClock(makeScene(31));
    clock.playing = true;
    clock.advance(clock.duration + 0.1);
    expect(clock.seconds).toBeCloseTo(0.1);
  });

  it("steps one shown frame at a time and wraps", () => {
    const scene = makeScene(4);
    const clock = new PlaybackClock(scene);
    clock.stepTo(-1);
    expect(clock.tick).toBe(scene.tickCount - 1);
    clock.stepTo(scene.tickCount);
    expect(clock.tick).toBe(0);
  });
});
