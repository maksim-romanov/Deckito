import { required } from "../core/dom";
import { onSceneChange } from "../core/player/scene-events";
import { LayerStack } from "../core/render/layer-stack";

const stack = new LayerStack(required(document, "#layers"));
onSceneChange((scene) => stack.setScene(scene));
