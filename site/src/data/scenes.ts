import type { SceneCatalog, SceneData, SceneSummary } from "../core/model/types";
import { parseSceneManifest, type SceneManifest } from "./scene-schema";

const manifests: SceneManifest[] = Object.entries(
  import.meta.glob<unknown>("/src/scenes/*/scene.json", { eager: true, import: "default" }),
).map(([path, raw]) => parseSceneManifest(path, raw));
const assetUrls = import.meta.glob<string>("/src/scenes/*/*.avif", { eager: true, query: "?url", import: "default" });

function resolver(id: string): (file: string) => string {
  return (file) => {
    const url = assetUrls[`/src/scenes/${id}/${file}`];
    if (url === undefined) throw new Error(`scene ${id}: missing file ${file}`);
    return url;
  };
}

export function sceneSummaries(): SceneSummary[] {
  return manifests
    .slice()
    .sort((first, second) => first.order - second.order || first.id.localeCompare(second.id))
    .map(({ id, title, short }) => ({ id, title, short }));
}

export function sceneData(id: string): SceneData {
  const manifest = manifests.find((candidate) => candidate.id === id);
  if (!manifest) throw new Error(`unknown scene ${id}`);
  const url = resolver(id);
  const urls = (files: string[][]): string[][] => files.map((names) => names.map(url));
  return {
    id,
    title: manifest.title,
    short: manifest.short,
    caption: manifest.caption,
    real: manifest.real.map(url),
    generated: urls(manifest.generated),
    thumbs: { real: manifest.thumbs.real.map(url), generated: urls(manifest.thumbs.generated) },
    layers: Object.fromEntries(Object.entries(manifest.layers).map(([key, file]) => [key, url(file)])),
    featured: manifest.featured,
  };
}

/** What the page needs before any scene file: the list of scenes and the picture to show first. */
export function sceneCatalog(base: string): SceneCatalog {
  const scenes = sceneSummaries();
  const first = scenes[0];
  if (!first) throw new Error("no scenes in src/scenes");
  const poster = sceneData(first.id).real[0];
  if (poster === undefined) throw new Error(`scene ${first.id} has no frames`);
  return { scenes, firstId: first.id, base, poster, version: __BUILD_ID__ };
}
