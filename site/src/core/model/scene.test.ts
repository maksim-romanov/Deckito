import { describe, expect, it } from "vitest";
import { makeScene } from "./fixtures";
import { generatedKey, realKey } from "./scene";

describe("Scene", () => {
  const scene = makeScene(4);

  it("shows three frames per real frame", () => {
    expect(scene.pairCount).toBe(3);
    expect(scene.tickCount).toBe(9);
  });

  it("maps ticks to real and generated frames", () => {
    expect(scene.position(0)).toEqual({ tick: 0, real: 0, slot: 0, t: 0 });
    expect(scene.position(1)).toMatchObject({ real: 0, slot: 1 });
    expect(scene.position(2).t).toBeCloseTo(2 / 3);
    expect(scene.position(3)).toMatchObject({ real: 1, slot: 0 });
  });

  it("needs the next real frame while a generated one is shown", () => {
    expect(scene.keysFrom(1, 0)).toEqual([realKey(0), generatedKey(0, 0), realKey(1)]);
    expect(scene.keysFrom(0, 0)).toEqual([realKey(0)]);
  });

  it("wraps around the end of the clip", () => {
    expect(scene.keysFrom(8, 1)).toContain(realKey(0));
  });

  it("lists every frame once, in play order", () => {
    const keys = scene.allKeysInPlayOrder();
    expect(keys).toHaveLength(4 + 3 * 2);
    expect(new Set(keys).size).toBe(keys.length);
    expect(keys[0]).toBe(realKey(0));
  });

  it("rejects an unknown frame", () => {
    expect(() => scene.url("r99")).toThrow();
  });
});
