import { required } from "../core/dom";
import { LayerStack } from "../core/layer-stack";
import { onSceneChange } from "../core/scene-events";

const stack = new LayerStack(required(document, "#layers"));
onSceneChange((scene) => stack.setScene(scene));
