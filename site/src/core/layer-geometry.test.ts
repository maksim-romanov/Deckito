import { describe, expect, it } from "vitest";
import { makeScene } from "./fixtures";
import { LAYER_DEFS } from "./layer-defs";
import { drawOrder, layerOffset, pickLayer, pointInQuad, projectQuad, type View } from "./layer-geometry";

const front: View = { yaw: 0, pitch: 0, spread: 1 };
const count = 5;

describe("layer geometry", () => {
  it("centres the stack on the origin", () => {
    expect(layerOffset(2, count, 1)).toBe(0);
    expect(layerOffset(0, count, 1)).toBeCloseTo(-layerOffset(4, count, 1));
  });

  it("projects a layer facing the camera as a centred rectangle", () => {
    const { corners } = projectQuad(front, 1, 2, count);
    const [first, , third] = corners;
    expect(first?.[0]).toBeCloseTo(-(third?.[0] ?? 0));
    expect(first?.[1]).toBeCloseTo(-(third?.[1] ?? 0));
  });

  it("tests whether a point lies inside a projected layer", () => {
    const { corners } = projectQuad(front, 1, 2, count);
    expect(pointInQuad([0, 0], corners)).toBe(true);
    expect(pointInQuad([0.99, 0.99], corners)).toBe(false);
  });

  it("picks the layer nearest the camera where layers overlap", () => {
    const picked = pickLayer([0, 0], front, 1, count);
    expect(picked).toBe(count - 1);
    expect(pickLayer([0.99, -0.99], front, 1, count)).toBe(-1);
  });

  it("draws far layers first", () => {
    const order = drawOrder(front, 1, count);
    expect(order[order.length - 1]).toBe(count - 1);
    expect(order[0]).toBe(0);
  });

  it("collapses to one point of depth when the spread is zero", () => {
    expect(layerOffset(0, count, 0)).toBeCloseTo(0);
  });
});

describe("layer definitions", () => {
  it("resolve a picture for every layer and generated frame", () => {
    const scene = makeScene(4);
    const names = [
      "depth",
      "edges",
      ...["flow", "holes", "fallback", "from_previous", "from_current"].flatMap((name) => [`${name}_1`, `${name}_2`]),
    ];
    const rich = Object.assign(Object.create(Object.getPrototypeOf(scene)), scene, {
      layers: Object.fromEntries(names.map((name) => [name, `/${name}.avif`])),
      featured: 1,
    });
    for (const layer of LAYER_DEFS) {
      expect(layer.url(rich, 1)).toMatch(/\.avif$/);
      expect(layer.url(rich, 2)).toMatch(/\.avif$/);
    }
    expect(LAYER_DEFS.find((layer) => layer.id === "result")?.url(rich, 2)).toBe("/gen-1-2.avif");
  });

  it("flag exactly the layers that differ between the two frames", () => {
    expect(LAYER_DEFS.filter((layer) => !layer.perSlot).map((layer) => layer.id)).toEqual([
      "previous",
      "current",
      "depth",
      "edges",
    ]);
  });
});
