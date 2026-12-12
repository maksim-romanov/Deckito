import type { State } from "./state";

export const MANUAL_FACTORS = [0, 2, 3] as const;
const TARGET_MIN = 30;
const TARGET_MAX = 90;
const TARGET_STEP = 5;
export const TARGET_NOTCHES = (TARGET_MAX - TARGET_MIN) / TARGET_STEP + 1;
export const REAL_LIMIT_MIN = 30;
export const REAL_LIMIT_STEP = 5;
const DISPLAY_HZ = 90;
const FACTOR_THREE_REAL_LIMIT = 30;
const OTHER_REAL_LIMIT = 45;

export const manualLabel = (factor: number): string => (factor === 0 ? "Off" : `${factor}x`);

export const realLimitMax = (factor: number): number =>
  factor === 3 ? FACTOR_THREE_REAL_LIMIT : OTHER_REAL_LIMIT;

export const imagesNeeded = (state: State): number => (state.auto ? 3 : state.factor);

export const restartNeeded = (state: State): boolean =>
  state.started_factor !== null && imagesNeeded(state) > state.started_factor;

export const evenRhythm = (target: number): boolean => DISPLAY_HZ % target === 0;

export const modeLine = (state: State): string => {
  if (!state.auto) return manualLabel(state.factor);
  if (state.exact_fill) return `Auto · fills up to ${state.target_fps} FPS`;
  if (state.auto_level === null) return "Auto · starting";
  if (state.auto_level === 0) return "Auto · game is fast enough";
  return `Auto · ${state.auto_level + 1}x`;
};

export const addedFps = (state: State): number | null =>
  state.real_fps !== null && state.shown_fps !== null
    ? Math.max(0, Math.round(state.shown_fps - state.real_fps))
    : null;

export const targetFromNotch = (index: number): number => TARGET_MIN + index * TARGET_STEP;

export const notchFromTarget = (fps: number): number => (fps - TARGET_MIN) / TARGET_STEP;
