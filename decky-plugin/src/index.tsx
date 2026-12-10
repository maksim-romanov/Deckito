import { callable, definePlugin, toaster } from "@decky/api";
import {
  ButtonItem,
  PanelSection,
  PanelSectionRow,
  SliderField,
  showModal,
  staticClasses,
  ToggleField,
} from "@decky/ui";
import { useCallback, useEffect, useRef, useState } from "react";
import { FaFilm } from "react-icons/fa";
import { LaunchOptionModal } from "./LaunchOptionModal";

interface State {
  state: "supported" | "unsupported" | "idle";
  game: string | null;
  factor: 0 | 2 | 3;
  auto: boolean;
  exact_fill: boolean;
  target_fps: number;
  real_limit: number;
  overlay: boolean;
  real_fps: number | null;
  shown_fps: number | null;
  hook_ms: number | null;
  lost_percent: number | null;
  started_factor: number | null;
  auto_level: number | null;
  layer_installed: boolean;
}

const getState = callable<[], State>("get_state");
const setFactor = callable<[factor: number], void>("set_factor");
const setAuto = callable<[enabled: boolean], void>("set_auto");
const setExactFill = callable<[enabled: boolean], void>("set_exact_fill");
const setTarget = callable<[fps: number], void>("set_target");
const setRealLimit = callable<[fps: number], void>("set_real_limit");
const setOverlay = callable<[visible: boolean], void>("set_overlay");

const MANUAL_FACTORS = [0, 2, 3];
const TARGET_MIN = 30;
const TARGET_MAX = 90;
const TARGET_STEP = 5;
const TARGET_NOTCHES = (TARGET_MAX - TARGET_MIN) / TARGET_STEP + 1;
const REAL_LIMIT_MIN = 30;
const REAL_LIMIT_STEP = 5;

const manualLabel = (factor: number) => (factor === 0 ? "Off" : `${factor}x`);

const realLimitMax = (factor: number) => (factor === 3 ? 30 : 45);

const imagesNeeded = (state: State) => (state.auto ? 3 : state.factor);

const restartNeeded = (state: State) =>
  state.started_factor !== null && imagesNeeded(state) > state.started_factor;

const evenRhythm = (target: number) => 90 % target === 0;

const modeLine = (state: State) => {
  if (!state.auto) return manualLabel(state.factor);
  if (state.exact_fill) return `Auto · fills up to ${state.target_fps} FPS`;
  if (state.auto_level === null) return "Auto · starting";
  if (state.auto_level === 0) return "Auto · game is fast enough";
  return `Auto · ${state.auto_level + 1}x`;
};

const StatusCard = ({ state }: { state: State }) => {
  const added =
    state.real_fps !== null && state.shown_fps !== null
      ? Math.max(0, Math.round(state.shown_fps - state.real_fps))
      : null;
  return (
    <>
      <PanelSectionRow>
        <div>
          Now: <b>{modeLine(state)}</b>
        </div>
      </PanelSectionRow>
      {restartNeeded(state) && (
        <PanelSectionRow>
          <div>Restart the game to use this setting.</div>
        </PanelSectionRow>
      )}
      <PanelSectionRow>
        <div>
          Real {state.real_fps ?? "–"} · Shown {state.shown_fps ?? "–"} · Added {added ?? "–"} FPS
        </div>
      </PanelSectionRow>
      <PanelSectionRow>
        <div>
          Present hook {state.hook_ms ?? "–"} ms · Lost frames {state.lost_percent ?? "–"}%
        </div>
      </PanelSectionRow>
    </>
  );
};

const LaunchOption = () => (
  <PanelSection title="Launch option">
    <PanelSectionRow>
      <ButtonItem
        layout="below"
        description="Adds or removes the Deckito argument for a game. Applies on the next launch."
        onClick={() => showModal(<LaunchOptionModal />)}
      >
        Add launch option
      </ButtonItem>
    </PanelSectionRow>
  </PanelSection>
);

const SLIDER_DELAY_MS = 400;
const TOGGLE_DELAY_MS = 120;

const Content = () => {
  const [state, setState] = useState<State | null>(null);
  const pending = useRef(0);
  const writes = useRef(0);
  const polling = useRef(false);
  const timers = useRef<Record<string, ReturnType<typeof setTimeout>>>({});

  const refresh = useCallback(async () => {
    if (polling.current || pending.current > 0) return;
    polling.current = true;
    const writesBefore = writes.current;
    try {
      const next = await getState();
      if (writes.current === writesBefore && pending.current === 0) setState(next);
    } catch (error) {
      console.error("Deckito: could not read state", error);
    } finally {
      polling.current = false;
    }
  }, []);

  useEffect(() => {
    refresh();
    const timer = setInterval(refresh, 2000);
    const waiting = timers.current;
    return () => {
      clearInterval(timer);
      for (const key of Object.keys(waiting)) clearTimeout(waiting[key]);
    };
  }, [refresh]);

  const change = (
    key: string,
    patch: Partial<State>,
    write: () => Promise<void>,
    delay: number,
  ) => {
    setState((current) => current && { ...current, ...patch });
    writes.current += 1;
    if (timers.current[key] === undefined) pending.current += 1;
    else clearTimeout(timers.current[key]);
    timers.current[key] = setTimeout(async () => {
      try {
        await write();
      } catch (error) {
        console.error(`Deckito: could not change ${key}`, error);
        toaster.toast({ title: "Deckito", body: "Not applied. Is the game still running?" });
      } finally {
        delete timers.current[key];
        pending.current -= 1;
        refresh();
      }
    }, delay);
  };

  if (!state) return <PanelSection title="Frame generation">Loading…</PanelSection>;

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
        <LaunchOption />
      </>
    );
  }
  if (state.state === "unsupported") {
    return (
      <>
        {notInstalled}
        <PanelSection title="Frame generation">{state.game} is not supported.</PanelSection>
        <LaunchOption />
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
            onChange={(enabled) =>
              change("auto", { auto: enabled }, () => setAuto(enabled), TOGGLE_DELAY_MS)
            }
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
                value={(state.target_fps - TARGET_MIN) / TARGET_STEP}
                min={0}
                max={TARGET_NOTCHES - 1}
                step={1}
                notchCount={TARGET_NOTCHES}
                notchLabels={[30, 45, 90].map((fps) => ({
                  notchIndex: (fps - TARGET_MIN) / TARGET_STEP,
                  label: `${fps}`,
                  value: (fps - TARGET_MIN) / TARGET_STEP,
                }))}
                notchTicksVisible
                showValue={false}
                onChange={(index) => {
                  const fps = TARGET_MIN + index * TARGET_STEP;
                  if (fps === state.target_fps) return;
                  change("target", { target_fps: fps }, () => setTarget(fps), SLIDER_DELAY_MS);
                }}
              />
            </PanelSectionRow>
            <PanelSectionRow>
              <ToggleField
                label="Exact fill (experimental)"
                description="Adds exactly the missing frames. Off: steps between none, 2x and 3x"
                checked={state.exact_fill}
                onChange={(enabled) =>
                  change(
                    "exact",
                    { exact_fill: enabled },
                    () => setExactFill(enabled),
                    TOGGLE_DELAY_MS,
                  )
                }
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
                  if (factor === undefined || factor === state.factor) return;
                  change(
                    "factor",
                    { factor: factor as State["factor"], real_limit: realLimitMax(factor) },
                    () => setFactor(factor),
                    SLIDER_DELAY_MS,
                  );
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
                  onChange={(fps) =>
                    change("limit", { real_limit: fps }, () => setRealLimit(fps), SLIDER_DELAY_MS)
                  }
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
            onChange={(visible) =>
              change("overlay", { overlay: visible }, () => setOverlay(visible), TOGGLE_DELAY_MS)
            }
          />
        </PanelSectionRow>
      </PanelSection>
      <LaunchOption />
    </>
  );
};

export default definePlugin(() => ({
  name: "Deckito",
  titleView: <div className={staticClasses.Title}>Deckito</div>,
  content: <Content />,
  icon: <FaFilm />,
  onDismount() {},
}));
