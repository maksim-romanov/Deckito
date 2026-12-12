import { describe, expect, it } from "vitest";
import { makeScene } from "../model/fixtures";
import { LAYER_DEFS } from "../model/layer-defs";
import {
  drawOrder,
  type LayerPose,
  layerOffset,
  pickPose,
  pointInQuad,
  poseLayer,
  type StackState,
} from "./layer-geometry";

const count = 5;
const ones = (value: number): number[] => Array.from({ length: count }, () => value);

const state = (overrides: Partial<StackState> = {}): StackState => ({
  view: { yaw: 0, pitch: 0, spread: 1 },
  focus: 0,
  cardYaw: 0,
  cardPitch: 0,
  reveal: ones(1),
  hover: ones(0),
  pull: ones(0),
  ...overrides,
});

const poses = (current: StackState, aspect = 0.9): LayerPose[] =>
  Array.from({ length: count }, (_, index) => poseLayer(index, count, current, aspect));

describe("layer poses", () => {
  it("centres the stack on the origin", () => {
    expect(layerOffset(2, count, 1)).toBeCloseTo(0);
    expect(layerOffset(0, count, 1)).toBeCloseTo(-layerOffset(4, count, 1));
  });

  it("keeps neighbouring layers in stack order when one is hovered at a wide turn", () => {
    const hover = ones(0);
    hover[2] = 1;
    const turned = state({ view: { yaw: -1.2, pitch: 0.3, spread: 1 }, hover });
    const order = drawOrder(poses(turned), ones(0));
    expect(order.indexOf(3)).toBeGreaterThan(order.indexOf(2));
    expect(order.indexOf(1)).toBeLessThan(order.indexOf(2));
  });

  it("projects a layer facing the camera as a centred rectangle", () => {
    const { corners } = poseLayer(2, count, state(), 0.9);
    expect(corners[0][0]).toBeCloseTo(-corners[2][0]);
    expect(corners[0][1]).toBeCloseTo(-corners[2][1]);
  });

  it("moves the stack right of the layer list on a wide canvas", () => {
    const narrow = poseLayer(2, count, state(), 0.9).corners;
    const wide = poseLayer(2, count, state(), 2).corners;
    expect(wide[0][0] + wide[2][0]).toBeGreaterThan(narrow[0][0] + narrow[2][0]);
  });

  it("hit-tests a point against a projected layer", () => {
    const { corners } = poseLayer(2, count, state(), 0.9);
    expect(pointInQuad([0, 0], corners)).toBe(true);
    expect(pointInQuad([0.99, 0.99], corners)).toBe(false);
  });

  it("picks the nearest layer where layers overlap", () => {
    expect(pickPose([0, 0], poses(state()))).toBe(count - 1);
    expect(pickPose([0.99, -0.99], poses(state()))).toBe(-1);
  });

  it("draws far layers first and a pulled card last", () => {
    const order = drawOrder(poses(state()), ones(0));
    expect(order[0]).toBe(0);
    expect(order[count - 1]).toBe(count - 1);
    const pulled = state({ pull: [1, 0, 0, 0, 0] });
    expect(drawOrder(poses(pulled), pulled.pull).at(-1)).toBe(0);
  });

  it("moves a pulled card to the front of the camera and makes it larger", () => {
    const resting = poseLayer(0, count, state(), 0.9);
    const pulled = poseLayer(0, count, state({ pull: [1, 0, 0, 0, 0], focus: 1 }), 0.9);
    expect(pulled.viewDepth).toBeGreaterThan(resting.viewDepth);
    const width = (pose: LayerPose): number => Math.abs(pose.corners[1][0] - pose.corners[0][0]);
    expect(width(pulled)).toBeGreaterThan(width(resting));
  });

  it("keeps a pulled card inside the picture on wide and narrow stages", () => {
    for (const aspect of [0.8, 0.9, 2, 2.6]) {
      const { corners } = poseLayer(0, count, state({ pull: [1, 0, 0, 0, 0], focus: 1 }), aspect);
      for (const [x, y] of corners) {
        expect(Math.abs(x)).toBeLessThanOrEqual(1.001);
        expect(Math.abs(y)).toBeLessThanOrEqual(1.001);
      }
    }
  });

  it("flies layers in from a pile while they are revealed", () => {
    const folded = poseLayer(4, count, state({ reveal: ones(0) }), 0.9);
    const built = poseLayer(4, count, state(), 0.9);
    expect(folded.viewDepth).not.toBeCloseTo(built.viewDepth);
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

  it("give every layer its own hue", () => {
    expect(new Set(LAYER_DEFS.map((layer) => layer.hue)).size).toBe(LAYER_DEFS.length);
  });
});
