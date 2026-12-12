import type { PanelController } from "./panel-controller";
import type { Backend, LaunchOptionsPort } from "./ports";

export interface App {
  controller: PanelController;
  backend: Backend;
  launchOptions: LaunchOptionsPort;
  version: string;
}
