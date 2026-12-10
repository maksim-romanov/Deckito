import { ComparePlayer, type PlayerElements } from "../core/compare-player";
import { measureRefreshRate } from "../core/refresh-rate";
import { Scene } from "../core/scene";
import { announceScene } from "../core/scene-events";
import type { SceneCatalog, SceneData, SceneSummary } from "../core/types";

const FULL_SPEED_RATE = 85;
const SLOW_SPEED = 0.25;

function required<T extends Element>(selector: string): T {
  const element = document.querySelector<T>(selector);
  if (!element) throw new Error(`missing ${selector}`);
  return element;
}

function playerElements(): PlayerElements {
  return {
    root: required("#compare"),
    stage: required("#stage"),
    canvas: required("#stage canvas"),
    poster: required("#poster"),
    status: required("#status"),
    retry: required("#retry"),
    divider: required("#divider"),
    leftLabel: required("#left-label"),
    counter: required("#counter"),
    caption: required("#caption"),
    strip: required("#strip"),
    holdPlayhead: required("#hold-playhead"),
    playButton: required("#play"),
    previousButton: required("#previous"),
    nextButton: required("#next"),
    speedButtons: [...document.querySelectorAll<HTMLButtonElement>("[data-speed]")],
    modeButtons: [...document.querySelectorAll<HTMLButtonElement>("[data-mode]")],
    slowNote: required("#slow-note"),
  };
}

async function fetchScene(entry: SceneSummary): Promise<Scene> {
  const response = await fetch(`${import.meta.env.BASE_URL}/scenes/${entry.id}.json`);
  if (!response.ok) throw new Error(String(response.status));
  return new Scene((await response.json()) as SceneData);
}

function start(): void {
  const catalog = JSON.parse(required("#catalog").textContent ?? "{}") as SceneCatalog;
  const reducedMotion = matchMedia("(prefers-reduced-motion: reduce)").matches;
  const player = new ComparePlayer(playerElements(), { speed: 1, reducedMotion });
  const cache = new Map<string, Scene>([[catalog.first.id, new Scene(catalog.first)]]);
  const tabsHost = required("#scene-tabs");

  const show = async (entry: SceneSummary): Promise<void> => {
    for (const tab of tabsHost.querySelectorAll("button")) {
      tab.setAttribute("aria-pressed", String(tab.dataset["scene"] === entry.id));
    }
    try {
      let scene = cache.get(entry.id);
      if (!scene) {
        scene = await fetchScene(entry);
        cache.set(entry.id, scene);
      }
      player.setScene(scene);
      announceScene(scene);
    } catch {
      player.showStatus("Could not load this scene.", true);
    }
  };

  for (const entry of catalog.scenes) {
    const tab = document.createElement("button");
    tab.type = "button";
    tab.textContent = entry.title;
    tab.dataset["scene"] = entry.id;
    tab.addEventListener("click", () => void show(entry));
    tabsHost.append(tab);
  }
  void show(catalog.first);
  void measureRefreshRate().then((rate) => {
    required("#refresh").textContent = `Your screen: ${rate} Hz`;
    player.setSpeed(rate >= FULL_SPEED_RATE ? 1 : SLOW_SPEED);
  });
}

start();
