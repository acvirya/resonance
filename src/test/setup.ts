import '@testing-library/jest-dom/vitest';
import { afterEach, vi } from 'vitest';
import { cleanup } from '@testing-library/svelte';

// jsdom has no Web Animations API. Exercise the reduced-motion paths in component tests.
vi.stubGlobal('matchMedia', (media: string) => ({
  media,
  matches: media === '(prefers-reduced-motion: reduce)',
  addEventListener() {},
  removeEventListener() {},
}));

// jsdom has no layout engine. Browser tests exercise the actual resize callbacks.
vi.stubGlobal(
  'ResizeObserver',
  class {
    observe() {}
    disconnect() {}
  },
);

vi.mock('@tauri-apps/api/core', () => ({
  invoke: vi.fn(),
  isTauri: () => false,
  Channel: class<T> {
    onmessage: (message: T) => void;
    constructor(onmessage: (message: T) => void) {
      this.onmessage = onmessage;
    }
  },
}));
afterEach(() => cleanup());
