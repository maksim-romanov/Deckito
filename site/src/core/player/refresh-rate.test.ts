import { expect, it } from "vitest";
import { nearestCommonRate } from "./refresh-rate";

it("snaps a measured rate to the nearest common one", () => {
  expect(nearestCommonRate(59.4)).toBe(60);
  expect(nearestCommonRate(143.2)).toBe(144);
  expect(nearestCommonRate(89.1)).toBe(90);
  expect(nearestCommonRate(75.9)).toBe(75);
});
