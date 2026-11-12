import { fireEvent, render, screen } from '@testing-library/svelte';
import { createRawSnippet } from 'svelte';
import { afterEach, expect, it, vi } from 'vitest';
import VirtualList from './VirtualList.svelte';

afterEach(() => vi.unstubAllGlobals());

it('discards deferred scroll and resize work after the list is removed', async () => {
  let scrollFrame: FrameRequestCallback | undefined;
  let resize: ResizeObserverCallback | undefined;
  const cancel = vi.fn();
  const disconnect = vi.fn();
  vi.stubGlobal('requestAnimationFrame', (callback: FrameRequestCallback) => {
    scrollFrame = callback;
    return 123;
  });
  vi.stubGlobal('cancelAnimationFrame', cancel);
  vi.stubGlobal(
    'ResizeObserver',
    class {
      constructor(callback: ResizeObserverCallback) {
        resize = callback;
      }
      observe() {}
      disconnect = disconnect;
    },
  );
  const view = render(VirtualList, {
    items: Array.from({ length: 100 }, (_, i) => i),
    rowHeight: 64,
    label: 'Tracks',
    getKey: (_item: unknown, index: number) => index,
    children: createRawSnippet<[unknown, number]>((item) => ({
      render: () => `<span>${item()}</span>`,
    })),
  });
  const list = screen.getByRole('list', { name: 'Tracks' });
  list.scrollTop = 1000;
  await fireEvent.scroll(list);
  expect(scrollFrame).toBeDefined();
  view.unmount();
  expect(cancel).toHaveBeenCalledWith(123);
  expect(disconnect).toHaveBeenCalledOnce();
  // A callback already dispatched by the browser may outlive cancellation.
  expect(() => scrollFrame!(0)).not.toThrow();
  expect(() => resize!([], {} as ResizeObserver)).not.toThrow();
});

it('preserves scroll for refreshed items and resets only when the query key changes', async () => {
  vi.stubGlobal(
    'ResizeObserver',
    class {
      observe() {}
      disconnect() {}
    },
  );
  const items = Array.from({ length: 100 }, (_, i) => i);
  const view = render(VirtualList, {
    items,
    rowHeight: 64,
    label: 'Tracks',
    resetKey: 'query-1',
    getKey: (_item: unknown, index: number) => index,
    children: createRawSnippet<[unknown, number]>((item) => ({
      render: () => `<span>${item()}</span>`,
    })),
  });
  const list = screen.getByRole('list', { name: 'Tracks' });
  list.scrollTop = 1600;
  await fireEvent.scroll(list);
  await view.rerender({ items: [...items] });
  expect(list.scrollTop).toBe(1600);
  await view.rerender({ resetKey: 'query-2' });
  expect(list.scrollTop).toBe(0);
});
