export interface InstalledGame {
  appId: number;
  name: string;
  isShortcut: boolean;
}

export const filterGames = (games: InstalledGame[], query: string): InstalledGame[] => {
  const needle = query.trim().toLocaleLowerCase();
  return needle ? games.filter((game) => game.name.toLocaleLowerCase().includes(needle)) : games;
};
