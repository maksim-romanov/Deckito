import { callable } from "@decky/api";
import type { Backend, LaunchOptionAnalysis } from "../application/ports";
import type { State } from "../domain/state";

export const createDeckyBackend = (): Backend => {
  const getState = callable<[], State>("get_state");
  const setFactor = callable<[factor: number], void>("set_factor");
  const setAuto = callable<[enabled: boolean], void>("set_auto");
  const setExactFill = callable<[enabled: boolean], void>("set_exact_fill");
  const setTarget = callable<[fps: number], void>("set_target");
  const setRealLimit = callable<[fps: number], void>("set_real_limit");
  const setOverlay = callable<[visible: boolean], void>("set_overlay");
  const analyzeLaunchOption = callable<[options: string], LaunchOptionAnalysis>(
    "analyze_launch_option",
  );
  const changeLaunchOption = callable<[options: string, enabled: boolean], string | null>(
    "change_launch_option",
  );
  return {
    getState: () => getState(),
    setFactor: (factor) => setFactor(factor),
    setAuto: (enabled) => setAuto(enabled),
    setExactFill: (enabled) => setExactFill(enabled),
    setTarget: (fps) => setTarget(fps),
    setRealLimit: (fps) => setRealLimit(fps),
    setOverlay: (visible) => setOverlay(visible),
    analyzeLaunchOption: (options) => analyzeLaunchOption(options),
    changeLaunchOption: (options, enabled) => changeLaunchOption(options, enabled),
  };
};
