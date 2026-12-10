import type { SceneData, SceneSummary } from "../core/types";

interface SceneManifest {
  id: string;
  title: string;
  order: number;
  caption: string;
  real: string[];
  generated: string[][];
  layers: Record<string, string>;
  featured: number;
}

const manifests = import.meta.glob<SceneManifest>("/src/scenes/*/scene.json", { eager: true, import: "default" });
const assetUrls = import.meta.glob<string>("/src/scenes/*/*.avif", { eager: true, query: "?url", import: "default" });

function resolver(id: string): (file: string) => string {
  return (file) => {
    const url = assetUrls[`/src/scenes/${id}/${file}`];
    if (url === undefined) throw new Error(`scene ${id}: missing file ${file}`);
    return url;
  };
}

export function sceneSummaries(): SceneSummary[] {
  return Object.values(manifests)
    .sort((first, second) => first.order - second.order || first.id.localeCompare(second.id))
    .map(({ id, title }) => ({ id, title }));
}

export function sceneData(id: string): SceneData {
  const manifest = Object.values(manifests).find((candidate) => candidate.id === id);
  if (!manifest) throw new Error(`unknown scene ${id}`);
  const url = resolver(id);
  return {
    id,
    title: manifest.title,
    caption: manifest.caption,
    real: manifest.real.map(url),
    generated: manifest.generated.map((files) => files.map(url)),
    layers: Object.fromEntries(Object.entries(manifest.layers).map(([key, file]) => [key, url(file)])),
    featured: manifest.featured,
  };
}
