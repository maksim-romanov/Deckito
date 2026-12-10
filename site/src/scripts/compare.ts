import { ComparePlayer } from "../core/compare-player";
import { required } from "../core/dom";
import { measureRefreshRate } from "../core/refresh-rate";
import { onSceneChange, onSceneFailure } from "../core/scene-events";

const player = new ComparePlayer(required(document, "#compare"));
onSceneChange((scene) => player.setScene(scene));
onSceneFailure((message) => player.showStatus(message, true));
void measureRefreshRate().then((rate) => player.setRefreshRate(rate));
