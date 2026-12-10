const APP_TYPE_GAME = 1;
const APP_TYPE_SHORTCUT = 1073741824;

export interface InstalledGame {
  appId: number;
  name: string;
  isShortcut: boolean;
}

interface AppOverview {
  appid?: number;
  display_name?: string;
  sort_as?: string;
  app_type?: number;
}

interface AppDetails {
  strLaunchOptions?: unknown;
  strShortcutLaunchOptions?: unknown;
}

interface SteamApps {
  RegisterForAppDetails?: (
    appId: number,
    callback: (details: AppDetails | null | undefined) => void,
  ) => { unregister?: () => void } | undefined;
  SetAppLaunchOptions?: (appId: number, options: string) => void;
  SetShortcutLaunchOptions?: (appId: number, options: string) => void;
}

const steamApps = (): SteamApps | undefined =>
  (globalThis as { SteamClient?: { Apps?: SteamApps } }).SteamClient?.Apps;

export const isSteamLaunchOptionApiAvailable = (): boolean => {
  const apps = steamApps();
  return (
    typeof apps?.RegisterForAppDetails === "function" &&
    typeof apps?.SetAppLaunchOptions === "function" &&
    typeof apps?.SetShortcutLaunchOptions === "function"
  );
};

export const getInstalledGames = (): InstalledGame[] => {
  const store = (
    globalThis as { collectionStore?: { localGamesCollection?: { allApps?: AppOverview[] } } }
  ).collectionStore;
  const games = new Map<number, InstalledGame & { sortKey: string }>();
  for (const app of store?.localGamesCollection?.allApps ?? []) {
    const appId = Number(app?.appid);
    if (!Number.isInteger(appId) || appId <= 0 || games.has(appId)) continue;
    const isShortcut = app.app_type === APP_TYPE_SHORTCUT;
    if (!isShortcut && app.app_type !== undefined && app.app_type !== APP_TYPE_GAME) continue;
    const name = app.display_name?.trim() || String(appId);
    games.set(appId, {
      appId,
      name,
      isShortcut,
      sortKey: (app.sort_as || name).toLocaleLowerCase(),
    });
  }
  return [...games.values()]
    .sort((left, right) => left.sortKey.localeCompare(right.sortKey))
    .map(({ appId, name, isShortcut }) => ({ appId, name, isShortcut }));
};

export const filterGames = (games: InstalledGame[], query: string): InstalledGame[] => {
  const needle = query.trim().toLocaleLowerCase();
  return needle ? games.filter((game) => game.name.toLocaleLowerCase().includes(needle)) : games;
};

/** Reports the game's launch options now and after every change until stopped. Replies without the string are ignored so a later write never starts from an empty guess. */
export const watchLaunchOptions = (
  game: InstalledGame,
  onOptions: (options: string) => void,
): (() => void) => {
  const apps = steamApps();
  if (typeof apps?.RegisterForAppDetails !== "function")
    throw new Error("Steam app details are unavailable");
  let active = true;
  const registration = apps.RegisterForAppDetails(game.appId, (details) => {
    const options = game.isShortcut ? details?.strShortcutLaunchOptions : details?.strLaunchOptions;
    if (active && typeof options === "string") onOptions(options);
  });
  return () => {
    active = false;
    registration?.unregister?.();
  };
};

export const writeLaunchOptions = (game: InstalledGame, options: string): void => {
  const apps = steamApps();
  const setter = game.isShortcut ? apps?.SetShortcutLaunchOptions : apps?.SetAppLaunchOptions;
  if (typeof setter !== "function") throw new Error("Steam launch options cannot be changed");
  setter.call(apps, game.appId, options);
};
