type ManualFactor = 0 | 2 | 3;

export interface State {
  state: "supported" | "unsupported" | "idle";
  game: string | null;
  factor: ManualFactor;
  auto: boolean;
  exact_fill: boolean;
  target_fps: number;
  real_limit: number;
  overlay: boolean;
  hook_ms: number | null;
  lost_percent: number | null;
  started_factor: number | null;
  auto_level: number | null;
  layer_installed: boolean;
}
