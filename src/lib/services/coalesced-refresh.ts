/** One reader at a time; invalidations during a read always trigger a trailing read. */
export function coalescedRefresh<T>(read: () => Promise<T>, publish: (value: T) => void) {
  let pending: Promise<void> | null = null;
  let dirty = false;
  let disposed = false;
  return {
    refresh(): Promise<void> {
      if (disposed) return Promise.resolve();
      dirty = true;
      if (pending) return pending;
      const run = async () => {
        while (dirty && !disposed) {
          dirty = false;
          const value = await read();
          // Do not briefly publish a value already known to be stale.
          if (!dirty && !disposed) publish(value);
        }
      };
      pending = run().finally(() => {
        pending = null;
      });
      return pending;
    },
    dispose() {
      disposed = true;
    },
  };
}
