import { all, required } from "../core/dom";
import { Scene } from "../core/model/scene";
import type { SceneCatalog } from "../core/model/types";
import { createCachedLoader } from "../core/player/cached-loader";
import { announceScene, announceSceneFailure } from "../core/player/scene-events";
import { createHttpSceneData } from "./http-scene-data";

const catalog = JSON.parse(required(document, "#catalog").textContent ?? "{}") as SceneCatalog;
const fetchSceneData = createHttpSceneData(catalog);
const loadScene = createCachedLoader(async (id) => new Scene(await fetchSceneData(id)));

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
