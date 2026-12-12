import { Scene } from "./scene";

export function makeScene(realCount: number): Scene {
  return new Scene({
    id: "test",
    title: "Test",
    short: "Test",
    caption: "",
    real: Array.from({ length: realCount }, (_, index) => `/real-${index}.avif`),
    generated: Array.from({ length: realCount - 1 }, (_, pair) => [`/gen-${pair}-1.avif`, `/gen-${pair}-2.avif`]),
    thumbs: {
      real: Array.from({ length: realCount }, (_, index) => `/thumb-real-${index}.avif`),
      generated: Array.from({ length: realCount - 1 }, (_, pair) => [
        `/thumb-gen-${pair}-1.avif`,
        `/thumb-gen-${pair}-2.avif`,
      ]),
    },
    layers: {},
    featured: 0,
  });
}
