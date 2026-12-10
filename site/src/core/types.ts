export interface SceneSummary {
  id: string;
  title: string;
}

/** A scene as the page uses it: every file name already resolved to its final URL. */
export interface SceneData extends SceneSummary {
  caption: string;
  real: string[];
  generated: string[][];
  layers: Record<string, string>;
  featured: number;
}

export interface SceneCatalog {
  scenes: SceneSummary[];
  first: SceneData;
}

export interface Position {
  tick: number;
  real: number;
  slot: number;
  t: number;
}
