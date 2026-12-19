import { expect, test } from '@playwright/test';
import { installTauriFixture } from './tauri';

test('Android controls start while the first audio source is still loading', async ({ page }) => {
  await installTauriFixture(page, { platform: 'android', trackCount: 3 });
  await page.addInitScript(() => {
    const target = window as Window & { mediaStates?: object[]; resonanceMedia?: object };
    const states: object[] = [];
    target.mediaStates = states;
    target.resonanceMedia = { postMessage: (json: string) => { states.push(JSON.parse(json)); } };
  });
  let releaseAudio!: () => void;
  const audioGate = new Promise<void>((resolve) => { releaseAudio = resolve; });
  await page.route('**/fixture.wav', async (route) => {
    await audioGate;
    await route.fallback();
  });
  await page.goto('/collections');
  const mediaStates = () => page.evaluate(() =>
    (window as Window & { mediaStates?: object[] }).mediaStates ?? [],
  );
  try {
    await page.getByRole('row', { name: 'Play Song 00000', exact: true }).click();
    await expect.poll(mediaStates).toEqual([expect.objectContaining({
      title: 'Song 00000', state: 'buffering', position: 0,
    })]);
  } finally {
    releaseAudio();
  }
  await expect.poll(async () => (await mediaStates()).at(-1)).toMatchObject({
    title: 'Song 00000', state: 'playing',
  });
  expect(await mediaStates()).not.toContainEqual({});
});

test('Android controls publish queue state and use the existing playback commands', async ({ page }) => {
  await installTauriFixture(page, { platform: 'android', trackCount: 3 });
  await page.addInitScript(() => {
    const target = window as Window & { mediaState?: object; resonanceMedia?: object };
    target.resonanceMedia = { postMessage: (json: string) => { target.mediaState = JSON.parse(json); } };
  });
  await page.goto('/collections');
  const row = page.getByRole('row', { name: 'Play Song 00000', exact: true });
  await row.click();
  const mediaState = () => page.evaluate(() => (window as Window & { mediaState?: object }).mediaState);
  const control = (action: string) => page.evaluate((action) => {
    window.dispatchEvent(new CustomEvent('resonance:media-control', { detail: { action } }));
  }, action);
  await expect.poll(mediaState).toMatchObject({ title: 'Song 00000', state: 'playing' });
  await control('pause');
  await expect.poll(mediaState).toMatchObject({ title: 'Song 00000', state: 'paused' });
  await control('play');
  await expect.poll(mediaState).toMatchObject({ title: 'Song 00000', state: 'playing' });
  await page.getByRole('button', { name: 'Actions for Song 00001' }).click();
  await page.getByRole('menuitem', { name: 'Queue Last' }).click();
  await control('next');
  await expect.poll(mediaState).toMatchObject({ title: 'Song 00001', state: 'playing' });
  await control('previous');
  await expect.poll(mediaState).toMatchObject({ title: 'Song 00000', state: 'playing' });
});

test('natural queue advance starts audible audio while the Android WebView is in the background', async ({ page }) => {
  await installTauriFixture(page, { platform: 'android', trackCount: 3 });
  await page.addInitScript(() => {
    const target = window as Window & {
      latestAudio?: HTMLMediaElement;
      mediaState?: object;
      resonanceMedia?: object;
    };
    target.resonanceMedia = { postMessage: (json: string) => { target.mediaState = JSON.parse(json); } };
    const play = HTMLMediaElement.prototype.play;
    HTMLMediaElement.prototype.play = function () {
      target.latestAudio = this;
      if (document.hidden && this.volume === 0) {
        return Promise.reject(new DOMException('Playback was paused to save power.', 'AbortError'));
      }
      return play.call(this);
    };
  });
  await page.goto('/collections');
  await page.getByRole('row', { name: 'Play Song 00000', exact: true }).click();
  const mediaState = () => page.evaluate(() => (window as Window & { mediaState?: object }).mediaState);
  await expect.poll(mediaState).toMatchObject({ title: 'Song 00000', state: 'playing' });
  await page.getByRole('button', { name: 'Actions for Song 00001' }).click();
  await page.getByRole('menuitem', { name: 'Queue Last' }).click();
  await page.evaluate(() => {
    Object.defineProperty(document, 'hidden', { get: () => true });
    const audio = (window as Window & { latestAudio?: HTMLMediaElement }).latestAudio;
    if (!audio) throw new Error('Expected the first track to be playing');
    audio.currentTime = audio.duration - 0.2;
  });
  await expect.poll(mediaState).toMatchObject({ title: 'Song 00001', state: 'playing' });
});
