/** Loads each id once and shares the pending result; a failed load is forgotten so the next call retries. */
export function createCachedLoader<T>(load: (id: string) => Promise<T>): (id: string) => Promise<T> {
  const loaded = new Map<string, Promise<T>>();
  return (id) => {
    let pending = loaded.get(id);
    if (!pending) {
      pending = load(id);
      pending.catch(() => loaded.delete(id));
      loaded.set(id, pending);
    }
    return pending;
  };
}
