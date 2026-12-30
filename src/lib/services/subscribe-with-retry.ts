type Unsubscribe = () => void;

// Tauri types unlisten as void, but the runtime can return a rejected promise.
export async function releaseListener(stop: Unsubscribe, onError: (error: unknown) => void) {
  try {
    await stop();
  } catch (error) {
    onError(error);
  }
}

/** Retry long-lived native listeners without overlapping registrations or leaking a late one. */
export function subscribeWithRetry(
  subscribe: () => Promise<Unsubscribe>,
  hooks: { onReady?: () => void; onError: (error: unknown) => void },
): Unsubscribe {
  let disposed = false;
  let unsubscribe: Unsubscribe | undefined;
  let timer: ReturnType<typeof setTimeout> | undefined;
  let delay = 1000;

  async function connect() {
    let stop: Unsubscribe;
    try {
      stop = await subscribe();
    } catch (error) {
      if (disposed) return;
      if (delay === 1000) hooks.onError(error);
      timer = setTimeout(connect, delay);
      delay = Math.min(60_000, delay * 2);
      return;
    }
    if (disposed) return releaseListener(stop, hooks.onError);
    unsubscribe = stop;
    hooks.onReady?.();
  }

  void connect();
  return () => {
    if (disposed) return;
    disposed = true;
    clearTimeout(timer);
    if (unsubscribe) void releaseListener(unsubscribe, hooks.onError);
  };
}
