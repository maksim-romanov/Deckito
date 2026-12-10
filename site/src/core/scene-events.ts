import type { Scene } from "./scene";

type Listener = (scene: Scene) => void;

const listeners = new Set<Listener>();
let current: Scene | null = null;

/** Tells every part of the page which scene is on screen. A late subscriber gets the current one at once. */
export function announceScene(scene: Scene): void {
  current = scene;
  for (const listener of listeners) listener(scene);
}

export function onSceneChange(listener: Listener): () => void {
  listeners.add(listener);
  if (current) listener(current);
  return () => listeners.delete(listener);
}
