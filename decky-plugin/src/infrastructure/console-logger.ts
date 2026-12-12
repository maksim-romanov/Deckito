import type { Logger } from "../application/ports";

export const createConsoleLogger = (): Logger => ({
  error: (message, error) => console.error(`Deckito: ${message}`, error),
});
