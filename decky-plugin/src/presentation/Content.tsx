import { PanelSection, PanelSectionRow, SliderField, ToggleField } from "@decky/ui";
import { useEffect, useSyncExternalStore } from "react";
import type { App } from "../application/app";
import {
  evenRhythm,
  MANUAL_FACTORS,
  manualLabel,
  notchFromTarget,
  REAL_LIMIT_MIN,
  REAL_LIMIT_STEP,
  realLimitMax,
  TARGET_NOTCHES,
  targetFromNotch,
} from "../domain/rules";
import { LaunchOption } from "./LaunchOption";
import { StatusCard } from "./StatusCard";

const SMOOTH_TARGETS = [30, 45, 90];

export const Content = ({ app }: { app: App }) => {
  const { controller, backend, launchOptions } = app;
  const state = useSyncExternalStore(controller.subscribe, controller.getSnapshot);
  useEffect(() => controller.start(), [controller]);

  if (!state) return <PanelSection title="Frame generation">Loading…</PanelSection>;

  const launchOption = <LaunchOption backend={backend} launchOptions={launchOptions} />;
  const notInstalled = !state.layer_installed && (
    <PanelSection title="Layer not installed">
      The Deckito layer was not found. Run install.sh from the release first.
    </PanelSection>
  );

  if (state.state === "idle") {
    return (
      <>
        {notInstalled}
        <PanelSection title="Frame generation">No game is running.</PanelSection>
        {launchOption}
      </>
    );
  }
  if (state.state === "unsupported") {
    return (
      <>
        {notInstalled}
        <PanelSection title="Frame generation">{state.game} is not supported.</PanelSection>
        {launchOption}
      </>
    );
  }

  return (
    <>
      {notInstalled}
      <PanelSection title={state.game ?? "Frame generation"}>
        <StatusCard state={state} />
        <PanelSectionRow>
          <ToggleField
            label="Auto"
            description="Hits your target FPS with as little generation as possible. Off: set 2x or 3x yourself"
            checked={state.auto}
            onChange={(enabled) => controller.setAuto(enabled)}
          />
        </PanelSectionRow>
        {state.auto ? (
          <>
            <PanelSectionRow>
              <SliderField
                label={`Target FPS: ${state.target_fps}`}
                description={
                  evenRhythm(state.target_fps)
                    ? "Frames shown per second"
                    : "Uneven pacing: 30, 45 and 90 are smoothest on this screen"
                }
                value={notchFromTarget(state.target_fps)}
                min={0}
                max={TARGET_NOTCHES - 1}
                step={1}
                notchCount={TARGET_NOTCHES}
                notchLabels={SMOOTH_TARGETS.map((fps) => ({
                  notchIndex: notchFromTarget(fps),
                  label: `${fps}`,
                  value: notchFromTarget(fps),
                }))}
                notchTicksVisible
                showValue={false}
                onChange={(index) => controller.setTarget(targetFromNotch(index))}
              />
            </PanelSectionRow>
            <PanelSectionRow>
              <ToggleField
                label="Exact fill (experimental)"
                description="Adds exactly the missing frames. Off: steps between none, 2x and 3x"
                checked={state.exact_fill}
                onChange={(enabled) => controller.setExactFill(enabled)}
              />
            </PanelSectionRow>
          </>
        ) : (
          <>
            <PanelSectionRow>
              <SliderField
                label="Frame generation"
                description="Off, 2x or 3x"
                value={MANUAL_FACTORS.indexOf(state.factor)}
                min={0}
                max={MANUAL_FACTORS.length - 1}
                step={1}
                notchCount={MANUAL_FACTORS.length}
                notchLabels={MANUAL_FACTORS.map((factor, index) => ({
                  notchIndex: index,
                  label: manualLabel(factor),
                  value: index,
                }))}
                notchTicksVisible
                showValue={false}
                onChange={(index) => {
                  const factor = MANUAL_FACTORS[index];
                  if (factor !== undefined) controller.setFactor(factor);
                }}
              />
            </PanelSectionRow>
            {state.factor === 2 && (
              <PanelSectionRow>
                <SliderField
                  label="Real FPS limit"
                  description={`Game frames per second; ${realLimitMax(state.factor)} is the most the screen can fill`}
                  value={Math.min(state.real_limit, realLimitMax(state.factor))}
                  min={REAL_LIMIT_MIN}
                  max={realLimitMax(state.factor)}
                  step={REAL_LIMIT_STEP}
                  showValue
                  onChange={(fps) => controller.setRealLimit(fps)}
                />
              </PanelSectionRow>
            )}
          </>
        )}
        <PanelSectionRow>
          <ToggleField
            label="FPS overlay"
            description="Real and shown FPS in the corner of the game"
            checked={state.overlay}
            onChange={(visible) => controller.setOverlay(visible)}
          />
        </PanelSectionRow>
      </PanelSection>
      {launchOption}
    </>
  );
};
