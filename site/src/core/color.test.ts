import { expect, it } from "vitest";
import { hslToRgb } from "./color";

it("converts the primary hues", () => {
  expect(hslToRgb(0, 1, 0.5)).toEqual([1, 0, 0]);
  const [red, green, blue] = hslToRgb(120, 1, 0.5);
  expect([red, green, blue].map((value) => Math.round(value * 100) / 100)).toEqual([0, 1, 0]);
  expect(hslToRgb(240, 1, 0.5).map((value) => Math.round(value * 100) / 100)).toEqual([0, 0, 1]);
});

it("is grey without saturation", () => {
  expect(hslToRgb(200, 0, 0.4)).toEqual([0.4, 0.4, 0.4]);
});
