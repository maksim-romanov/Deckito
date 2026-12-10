import { all, required } from "../core/dom";
import { Scene } from "../core/scene";
import { announceScene, announceSceneFailure } from "../core/scene-events";
import type { SceneCatalog, SceneData } from "../core/types";

const catalog = JSON.parse(required(document, "#catalog").textContent ?? "{}") as SceneCatalog;
const loaded = new Map<string, Promise<Scene>>();

function loadScene(id: string): Promise<Scene> {
  let pending = loaded.get(id);
  if (!pending) {
    pending = fetch(`${catalog.base}/scenes/${id}.json?v=${catalog.version}`)
      .then((response) => {
        if (!response.ok) throw new Error(String(response.status));
        return response.json() as Promise<SceneData>;
      })
      .then((data) => new Scene(data));
    pending.catch(() => loaded.delete(id));
    loaded.set(id, pending);
  }
  return pending;
}

const buttons = all<HTMLButtonElement>(document, "[data-scene]");
let latest = "";
let shown = "";

const markPressed = (id: string): void => {
  for (const button of buttons) button.setAttribute("aria-pressed", String(button.dataset["scene"] === id));
};

async function show(id: string): Promise<void> {
  latest = id;
  markPressed(id);
  try {
    const scene = await loadScene(id);
    if (latest !== id) return;
    shown = id;
    announceScene(scene);
  } catch {
    if (latest !== id) return;
    latest = shown;
    markPressed(shown);
    announceSceneFailure("Could not load this scene.");
  }
}

for (const button of buttons) {
  button.addEventListener("click", () => void show(button.dataset["scene"] ?? catalog.firstId));
}
void show(catalog.firstId);
