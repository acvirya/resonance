import { test } from 'node:test';
import assert from 'node:assert/strict';
import { installAudioProbe } from './audio-probe.mjs';

test('soak observation releases retired audio across thousands of transitions', async () => {
  class Audio extends EventTarget {
    src = 'http://loopback/audio';
    currentTime = 0;
    play() {
      return Promise.resolve();
    }
    getAttribute(name) {
      return name === 'src' ? this.src : null;
    }
  }
  const previousWindow = globalThis.window;
  const previousMedia = globalThis.HTMLMediaElement;
  globalThis.window = {};
  globalThis.HTMLMediaElement = Audio;
  try {
    installAudioProbe();
    let previous;
    for (let i = 0; i < 2000; i++) {
      const next = new Audio();
      await next.play();
      // The player prepares the replacement before releasing the old source.
      if (previous) previous.src = '';
      window.__pruneSoakAudio();
      assert.deepEqual([...window.__soakAudio], [next]);
      previous = next;
    }
    await previous.play();
    previous.dispatchEvent(new Event('playing'));
    assert.equal(window.__audioEvents.length, 1, 'replaying does not duplicate listeners');
    assert.equal(window.__audioEvents[0].name, 'playing');
    previous.src = '';
    window.__pruneSoakAudio();
    assert.equal(window.__soakAudio.size, 0);
  } finally {
    if (previousWindow === undefined) delete globalThis.window;
    else globalThis.window = previousWindow;
    if (previousMedia === undefined) delete globalThis.HTMLMediaElement;
    else globalThis.HTMLMediaElement = previousMedia;
  }
});
