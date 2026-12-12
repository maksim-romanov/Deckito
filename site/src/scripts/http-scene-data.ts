import type { SceneCatalog, SceneData } from "../core/model/types";

/** Fetches one recorded scene's JSON from the site; the version in the query busts stale caches. */
export function createHttpSceneData(catalog: SceneCatalog): (id: string) => Promise<SceneData> {
  return async (id) => {
    const response = await fetch(`${catalog.base}/scenes/${id}.json?v=${catalog.version}`);
    if (!response.ok) throw new Error(String(response.status));
    return (await response.json()) as SceneData;
  };
}
