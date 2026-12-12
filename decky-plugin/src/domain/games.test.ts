import { describe, expect, it } from "vitest";
import { filterGames, type InstalledGame } from "./games";

const games: InstalledGame[] = [
  { appId: 1, name: "Red Dead Redemption 2", isShortcut: false },
  { appId: 2, name: "Hogwarts Legacy", isShortcut: false },
  { appId: 3, name: "Heroic Launcher", isShortcut: true },
];

describe("filterGames", () => {
  it("returns every game for an empty or blank query", () => {
    expect(filterGames(games, "")).toBe(games);
    expect(filterGames(games, "   ")).toBe(games);
  });

  it("matches a part of the name without regard to case", () => {
    expect(filterGames(games, " DEAD ").map((game) => game.appId)).toEqual([1]);
    expect(filterGames(games, "LAUNCHER").map((game) => game.appId)).toEqual([3]);
  });

  it("returns nothing when no name matches", () => {
    expect(filterGames(games, "zzz")).toEqual([]);
  });
});
