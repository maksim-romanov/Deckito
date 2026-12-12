import { toaster } from "@decky/api";
import type { Notifier } from "../application/ports";

export const createToasterNotifier = (): Notifier => ({
  notify: (message) => toaster.toast({ title: "Deckito", body: message }),
});
