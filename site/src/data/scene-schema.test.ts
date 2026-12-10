import { describe, expect, it } from "vitest";
import { parseSceneManifest } from "./scene-schema";

const manifests = import.meta.glob<Record<string, unknown>>("../scenes/*/scene.json", {
  eager: true,
  import: "default",
});
const scenes = Object.entries(manifests).map(([path, manifest]) => ({
  id: path.split("/").at(-2) ?? "",
  manifest,
}));
const first = scenes[0]?.manifest ?? {};

describe("scene manifests", () => {
  it("finds the shipped scenes", () => {
    expect(scenes.length).toBeGreaterThan(0);
  });

  it.each(scenes)("accepts the $id scene", ({ id, manifest }) => {
    expect(parseSceneManifest(id, manifest).id).toBe(id);
  });

  it("rejects a scene whose generated groups do not match its real frames", () => {
    const generated = (first["generated"] as unknown[]).slice(1);
    expect(() => parseSceneManifest("broken", { ...first, generated })).toThrow(/generated groups/);
  });

  it("rejects a scene missing a layer", () => {
    const { depth: _depth, ...layers } = first["layers"] as Record<string, string>;
    expect(() => parseSceneManifest("broken", { ...first, layers })).toThrow(/missing layer depth/);
  });
});
