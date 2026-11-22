import { test } from 'node:test';
import assert from 'node:assert/strict';
import { installDetachedSoak } from './detached-soak.mjs';

test('the detached workload advances audio, checks routes, and removes its probes', (t) => {
  const routes = ['/', '/explore', '/library', '/collections', '/favorites', '/playlists'];
  const location = { pathname: '/' };
  const navigator = {};
  const audio = { src: 'fixture.wav', currentTime: 0, paused: false };
  const window = Object.assign(new EventTarget(), {
    __pruneSoakAudio() {},
    __soakAudio: new Set([audio]),
    __audioEvents: [{ name: 'playing' }],
  });
  const document = {
    body: { append() {} },
    createElement: () => ({
      click() {
        location.pathname = this.href;
      },
      remove() {},
    }),
  };
  const timer = new Map();
  let id = 0;
  // Swap the globals only for this synchronous test of the browser-serialized routine.
  for (const [key, value] of Object.entries({
    window,
    document,
    navigator,
    location,
    setInterval: (run) => {
      timer.set(++id, run);
      return id;
    },
    clearInterval: (id) => timer.delete(id),
  })) {
    const before = Object.getOwnPropertyDescriptor(globalThis, key);
    Object.defineProperty(globalThis, key, { configurable: true, value });
    t.after(() => {
      if (before) Object.defineProperty(globalThis, key, before);
      else delete globalThis[key];
    });
  }
  const connectivity = [];
  window.addEventListener('online', () => connectivity.push(navigator.onLine));
  window.addEventListener('offline', () => connectivity.push(navigator.onLine));
  installDetachedSoak({ routes, intervalMs: 10_000 });
  for (const path of routes) {
    audio.currentTime += 10;
    for (const run of timer.values()) run();
    assert.equal(location.pathname, path);
  }
  window.__audioEvents.push({ name: 'ended' }, { name: 'error', error: 3 });
  const report = window.__finishDetachedSoak();
  assert.equal(report.rounds, 6);
  assert.equal(report.navigationFailures, 0);
  assert.equal(report.progressObservations, 6);
  assert.deepEqual(connectivity, [false, true]);
  assert.deepEqual(report.audioEvents, { playing: 1, ended: 1, error: 1 });
  assert.deepEqual(report.errors, ['Media error 3']);
  assert.equal(timer.size, 0);
  assert.equal(window.__finishDetachedSoak, undefined);
});
