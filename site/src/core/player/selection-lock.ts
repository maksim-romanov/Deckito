const LOCKED_ATTRIBUTE = "data-selection-locked";

interface SelectionHost {
  documentElement: { toggleAttribute(name: string, force: boolean): boolean };
  addEventListener(type: "selectstart", listener: (event: Event) => void): void;
  removeEventListener(type: "selectstart", listener: (event: Event) => void): void;
  getSelection(): { removeAllRanges(): void } | null;
}

const refuse = (event: Event): void => event.preventDefault();

/** Stops a pointer drag from turning into a text selection; the returned function lifts the lock. */
export function lockSelection(host: SelectionHost = document): () => void {
  host.documentElement.toggleAttribute(LOCKED_ATTRIBUTE, true);
  host.addEventListener("selectstart", refuse);
  host.getSelection()?.removeAllRanges();
  return () => {
    host.documentElement.toggleAttribute(LOCKED_ATTRIBUTE, false);
    host.removeEventListener("selectstart", refuse);
  };
}
