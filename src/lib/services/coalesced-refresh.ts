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
        try {
          while (dirty && !disposed) {
            dirty = false;
            let value: T;
            try {
              value = await read();
            } catch (error) {
              if (disposed) return;
              if (dirty) continue;
              throw error;
            }
            // Do not briefly publish a value already known to be stale.
            if (!dirty && !disposed) publish(value);
          }
        } finally {
          // Release before resolving: an invalidation in the next microtask must
          // start another reader, rather than attach to an already completed one.
          pending = null;
        }
      };
      let resolve!: () => void, reject!: (error: unknown) => void;
      const completion = new Promise<void>((yes, no) => {
        resolve = yes;
        reject = no;
      });
      pending = completion;
      void run().then(resolve, reject);
      return completion;
    },
    dispose() {
      disposed = true;
    },
  };
}
