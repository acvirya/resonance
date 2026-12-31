import { invoke } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';
import { recordError } from '$lib/services/error-log';
import { subscribeWithRetry } from '$lib/services/subscribe-with-retry';

// One native listener for all visible artist rows. Only the refreshed channel
// needs to read image bytes after a background check.
const observers = new Map<string, Set<() => void>>();
let stop: (() => void) | undefined;
let initialized = false;

function refreshVisible() {
  initialized = true;
  for (const callbacks of observers.values()) {
    for (const reload of callbacks) reload();
  }
}

export function watchAvatar(channelId: string, update: (url: string | null) => void) {
  let version = 0;
  const reload = () => {
    const request = ++version;
    void invoke<string | null>('subscription_avatar', { channelId })
      .then((url) => {
        if (version === request) update(url);
      })
      .catch((error) => {
        if (version === request) recordError('Subscription avatar', error);
      });
  };

  const callbacks = observers.get(channelId) ?? new Set<() => void>();
  callbacks.add(reload);
  observers.set(channelId, callbacks);
  if (stop) {
    if (initialized) reload();
  } else {
    stop = subscribeWithRetry(
      () => listen<string | null>('subscription-news-updated', ({ payload }) => {
        if (payload) observers.get(payload)?.forEach((refresh) => refresh());
      }),
      {
        onReady: refreshVisible,
        onError: (error) => {
          recordError('Subscription avatar updates', error);
          refreshVisible();
        },
      },
    );
  }

  return () => {
    version++;
    callbacks.delete(reload);
    if (!callbacks.size) observers.delete(channelId);
    if (!observers.size) {
      stop?.();
      stop = undefined;
      initialized = false;
    }
  };
}
