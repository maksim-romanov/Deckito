import { required } from "../core/dom";
import { ComparePlayer } from "../core/player/compare-player";
import { measureRefreshRate } from "../core/player/refresh-rate";
import { onSceneChange, onSceneFailure } from "../core/player/scene-events";

const player = new ComparePlayer(required(document, "#compare"));
onSceneChange((scene) => player.setScene(scene));
onSceneFailure((message) => player.showStatus(message, true));
void measureRefreshRate().then((rate) => player.setRefreshRate(rate));
