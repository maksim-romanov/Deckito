import { PanelSection, PanelSectionRow, ToggleField, staticClasses } from "@decky/ui";
import { callable, definePlugin } from "@decky/api";
import { useEffect, useState } from "react";
import { FaFilm } from "react-icons/fa";

interface State {
  state: "supported" | "unsupported" | "idle";
  game: string | null;
  enabled: boolean;
  overlay: boolean;
  real_fps: number | null;
  shown_fps: number | null;
}

const getState = callable<[], State>("get_state");
const setEnabled = callable<[enabled: boolean], void>("set_enabled");
const setOverlay = callable<[visible: boolean], void>("set_overlay");

const Content = function () {
  const [state, setState] = useState<State | null>(null);

  useEffect(() => {
    let alive = true;
    const refresh = async () => {
      const next = await getState();
      if (alive) setState(next);
    };
    refresh();
    const timer = setInterval(refresh, 2000);
    return () => {
      alive = false;
      clearInterval(timer);
    };
  }, []);

  if (!state) return <PanelSection title="Frame generation">Loading…</PanelSection>;

  if (state.state === "idle") {
    return <PanelSection title="Frame generation">No game is running.</PanelSection>;
  }
  if (state.state === "unsupported") {
    return <PanelSection title="Frame generation">{state.game} is not supported.</PanelSection>;
  }

  return (
    <PanelSection title={state.game ?? "Frame generation"}>
      <PanelSectionRow>
        <ToggleField
          label="Generate frames"
          description="Turning it on takes effect after the game restarts"
          checked={state.enabled}
          onChange={async (enabled) => {
            await setEnabled(enabled);
            setState({ ...state, enabled });
          }}
        />
      </PanelSectionRow>
      <PanelSectionRow>
        <ToggleField
          label="FPS overlay"
          description="Real and shown FPS in the corner of the game"
          checked={state.overlay}
          onChange={async (visible) => {
            await setOverlay(visible);
            setState({ ...state, overlay: visible });
          }}
        />
      </PanelSectionRow>
      <PanelSectionRow>
        <div>
          Real: {state.real_fps ?? "–"} FPS · Shown: {state.shown_fps ?? "–"} FPS
        </div>
      </PanelSectionRow>
    </PanelSection>
  );
};

export default definePlugin(() => ({
  name: "Frame Gen Control",
  titleView: <div className={staticClasses.Title}>Frame Gen Control</div>,
  content: <Content />,
  icon: <FaFilm />,
  onDismount() {},
}));
