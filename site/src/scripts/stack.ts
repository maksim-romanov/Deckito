import { LayerStack, type LayerStackElements } from "../core/layer-stack";
import { onSceneChange } from "../core/scene-events";

function required<T extends Element>(selector: string): T {
  const element = document.querySelector<T>(selector);
  if (!element) throw new Error(`missing ${selector}`);
  return element;
}

const elements: LayerStackElements = {
  stage: required("#stack-stage"),
  canvas: required("#stack-canvas"),
  list: required("#layer-list"),
  slotButtons: [...document.querySelectorAll<HTMLButtonElement>("[data-slot]")],
  preview: required("#layer-preview"),
  title: required("#layer-title"),
  text: required("#layer-text"),
  explode: required("#explode"),
  status: required("#stack-status"),
};

const stack = new LayerStack(elements);
onSceneChange((scene) => stack.setScene(scene));
