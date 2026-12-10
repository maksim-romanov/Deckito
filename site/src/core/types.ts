export interface SceneSummary {
  id: string;
  title: string;
  short: string;
}

export interface SceneThumbs {
  real: string[];
  generated: string[][];
}

/** A scene as the page uses it: every file name already resolved to its final URL. */
export interface SceneData extends SceneSummary {
  caption: string;
  real: string[];
  generated: string[][];
  thumbs: SceneThumbs;
  layers: Record<string, string>;
  featured: number;
}

export interface SceneCatalog {
  scenes: SceneSummary[];
  firstId: string;
  base: string;
  poster: string;
  version: string;
}

export interface Position {
  tick: number;
  real: number;
  slot: number;
  t: number;
}
