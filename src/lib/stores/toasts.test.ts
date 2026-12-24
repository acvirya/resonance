import { expect, it, vi } from 'vitest';
import { ToastStore } from './toasts.svelte';
it('deduplicates and bounds notifications, supports dismissal, and expires messages', () => {
  vi.useFakeTimers();
  const store = new ToastStore();
  store.show('Offline');
  store.show(new Error('Offline'));
  expect(store.items).toHaveLength(1);
  for (let i = 0; i < 5; i++) store.show(`Problem ${i}`);
  expect(store.items.map((t) => t.message)).toEqual([
    'Problem 1',
    'Problem 2',
    'Problem 3',
    'Problem 4',
  ]);
  store.dismiss(store.items[0].id);
  expect(store.items).toHaveLength(3);
  vi.advanceTimersByTime(8000);
  expect(store.items).toEqual([]);
  vi.useRealTimers();
});

it('shows and deduplicates only redacted error messages', () => {
  const store = new ToastStore();
  store.show(new Error('Request failed: https://user:pass@example.test/lookup?token=first'));
  store.show('Request failed: https://example.test/lookup?token=second');
  expect(store.items.map(({ message }) => message)).toEqual([
    'Request failed: https://example.test/lookup',
  ]);
  store.clear();
});
