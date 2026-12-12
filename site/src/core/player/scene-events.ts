import type { Scene } from "../model/scene";

type SceneListener = (scene: Scene) => void;
type FailureListener = (message: string) => void;

const sceneListeners = new Set<SceneListener>();
const failureListeners = new Set<FailureListener>();
let current: Scene | null = null;

/** Tells every part of the page which scene is on screen. A late subscriber gets the current one at once. */
export function announceScene(scene: Scene): void {
  current = scene;
  for (const listener of sceneListeners) listener(scene);
}

export function announceSceneFailure(message: string): void {
  for (const listener of failureListeners) listener(message);
}

export function onSceneChange(listener: SceneListener): () => void {
  sceneListeners.add(listener);
  if (current) listener(current);
  return () => sceneListeners.delete(listener);
}

export function onSceneFailure(listener: FailureListener): () => void {
  failureListeners.add(listener);
  return () => failureListeners.delete(listener);
}
