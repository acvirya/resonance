import { expect, it } from 'vitest';
import { ConnectivityStore } from './connectivity.svelte';
it('distinguishes source failures from device connectivity and permanent video errors', () => {
  const store = new ConnectivityStore();
  expect(store.online).toBe(true);
  store.failed('Private video');
  expect(store.source).toBe('unknown');
  store.failed('The process timed out after 90 seconds');
  expect(store.source).toBe('unreachable');
  expect(store.online).toBe(true);
  store.succeeded();
  expect(store.source).toBe('reachable');
  const stop = store.connect();
  Object.defineProperty(navigator, 'onLine', { configurable: true, value: false });
  window.dispatchEvent(new Event('offline'));
  expect(store.online).toBe(false);
  Object.defineProperty(navigator, 'onLine', { configurable: true, value: true });
  stop();
});
