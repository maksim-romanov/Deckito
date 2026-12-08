import { DropdownItem, PanelSection, PanelSectionRow, ToggleField, staticClasses } from "@decky/ui";
import { callable, definePlugin } from "@decky/api";
import { useEffect, useState } from "react";
import { FaFilm } from "react-icons/fa";

interface State {
  games: string[];
  running: string | null;
  process: string | null;
  rates: { real_fps: number | null; shown_fps: number | null };
  profiles: Record<string, Record<string, string>>;
}

const getState = callable<[], State>("get_state");
const setValue = callable<[game: string, key: string, value: string], void>("set_value");

const LIMITS = [0, 30, 40, 45, 60];

const limitLabel = function (limit: number) {
  return limit === 0 ? "No limit" : `${limit} real FPS (about ${limit * 2} shown)`;
};

const Content = function () {
  const [state, setState] = useState<State | null>(null);
  const [chosen, setChosen] = useState<string | null>(null);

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
  if (state.games.length === 0) return <PanelSection title="Frame generation">No game profiles found.</PanelSection>;

  const game = state.running ?? chosen ?? state.games[0];
  const profile = state.profiles[game] ?? {};
  const limit = Number(profile.real_fps_limit ?? "0");
  const update = async (key: string, value: string) => {
    await setValue(game, key, value);
    setState({ ...state, profiles: { ...state.profiles, [game]: { ...profile, [key]: value } } });
  };

  return (
    <PanelSection title="Frame generation">
      {!state.running && (
        <PanelSectionRow>
          <DropdownItem
            label="Game profile"
            rgOptions={state.games.map((name) => ({ data: name, label: name }))}
            selectedOption={game}
            onChange={(option) => setChosen(option.data)}
          />
        </PanelSectionRow>
      )}
      <PanelSectionRow>
        <ToggleField
          label="Generate frames"
          description={state.running ? `Running: ${state.process}. Turning off works at once; turning on needs a game restart` : "Takes effect the next time the game starts"}
          checked={profile.mode === "present"}
          onChange={(enabled) => update("mode", enabled ? "present" : "off")}
        />
      </PanelSectionRow>
      <PanelSectionRow>
        <DropdownItem
          label="Real frame limit"
          rgOptions={LIMITS.map((value) => ({ data: value, label: limitLabel(value) }))}
          selectedOption={LIMITS.includes(limit) ? limit : 0}
          onChange={(option) => update("real_fps_limit", String(option.data))}
        />
      </PanelSectionRow>
      <PanelSectionRow>
        <div>
          Real: {state.rates.real_fps ?? "–"} FPS · Shown: {state.rates.shown_fps ?? "–"} FPS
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
