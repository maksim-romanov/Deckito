import { version } from "../package.json";
import type { App } from "./application/app";
import { PanelController } from "./application/panel-controller";
import { createConsoleLogger } from "./infrastructure/console-logger";
import { createDeckyBackend } from "./infrastructure/decky-backend";
import { createSteamLaunchOptions } from "./infrastructure/steam-launch-options";
import { createTimerScheduler } from "./infrastructure/timer-scheduler";
import { createToasterNotifier } from "./infrastructure/toaster-notifier";

export const composeApp = (): App => {
  const backend = createDeckyBackend();
  const controller = new PanelController({
    backend,
    notifier: createToasterNotifier(),
    logger: createConsoleLogger(),
    scheduler: createTimerScheduler(),
  });
  return { controller, backend, launchOptions: createSteamLaunchOptions(), version };
};
