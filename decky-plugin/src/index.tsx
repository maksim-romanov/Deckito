import { ButtonItem, PanelSection, PanelSectionRow, ToggleField, showModal, staticClasses } from "@decky/ui";
import { callable, definePlugin } from "@decky/api";
import { useEffect, useState } from "react";
import { FaFilm } from "react-icons/fa";
import { LaunchOptionModal } from "./LaunchOptionModal";

interface State {
  state: "supported" | "unsupported" | "idle";
  game: string | null;
  enabled: boolean;
  overlay: boolean;
  real_fps: number | null;
  shown_fps: number | null;
  layer_installed: boolean;
}

const getState = callable<[], State>("get_state");
const setEnabled = callable<[enabled: boolean], void>("set_enabled");
const setOverlay = callable<[visible: boolean], void>("set_overlay");

const LaunchOption = function () {
  return (
    <PanelSection title="Launch option">
      <PanelSectionRow>
        <ButtonItem
          layout="below"
          description="Adds or removes the deck-framegen argument for a game. Applies on the next launch."
          onClick={() => showModal(<LaunchOptionModal />)}
        >
          Add launch option
        </ButtonItem>
      </PanelSectionRow>
    </PanelSection>
  );
};

const Content = function () {
  const [state, setState] = useState<State | null>(null);

  useEffect(() => {
    let alive = true;
    const refresh = async () => {
      try {
        const next = await getState();
        if (alive) setState(next);
      } catch (error) {
        console.error("deck-framegen: could not read state", error);
      }
    };
    refresh();
    const timer = setInterval(refresh, 2000);
    return () => {
      alive = false;
      clearInterval(timer);
    };
  }, []);

  if (!state) return <PanelSection title="Frame generation">Loading…</PanelSection>;

  const notInstalled = !state.layer_installed && (
    <PanelSection title="Layer not installed">
      The deck-framegen layer was not found. Run install.sh from the release first.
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
    <PanelSection title={state.game ?? "Frame generation"}>
      <PanelSectionRow>
        <ToggleField
          label="Generate frames"
          description="Turning it on takes effect after the game restarts"
          checked={state.enabled}
          onChange={async (enabled) => {
            try {
              await setEnabled(enabled);
              setState({ ...state, enabled });
            } catch (error) {
              console.error("deck-framegen: could not change mode", error);
            }
          }}
        />
      </PanelSectionRow>
      <PanelSectionRow>
        <ToggleField
          label="FPS overlay"
          description="Real and shown FPS in the corner of the game"
          checked={state.overlay}
          onChange={async (visible) => {
            try {
              await setOverlay(visible);
              setState({ ...state, overlay: visible });
            } catch (error) {
              console.error("deck-framegen: could not change overlay", error);
            }
          }}
        />
      </PanelSectionRow>
      <PanelSectionRow>
        <div>
          Real: {state.real_fps ?? "–"} FPS · Shown: {state.shown_fps ?? "–"} FPS
        </div>
      </PanelSectionRow>
    </PanelSection>
    <LaunchOption />
    </>
  );
};

export default definePlugin(() => ({
  name: "Frame Gen Control",
  titleView: <div className={staticClasses.Title}>Frame Gen Control</div>,
  content: <Content />,
  icon: <FaFilm />,
  onDismount() {},
}));
