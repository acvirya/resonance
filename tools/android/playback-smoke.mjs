import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { setTimeout as delay } from 'node:timers/promises';
import { chromium, expect } from '@playwright/test';

const [sampleId, nextId] = process.argv.slice(2);
const backOnly = process.argv.includes('--back-only');
const playbackOnly = process.argv.includes('--playback-only');
const foregroundOnly = process.argv.includes('--foreground-only');
assert.ok(sampleId && nextId && sampleId !== nextId, 'Pass two downloaded YouTube IDs');
const pkg = 'com.virya.tauri_app.debug';
const adb = (...args) => execFileSync('adb', args, { encoding: 'utf8', timeout: 10000 }).trim();
const key = (value) => adb('shell', 'input', 'keyevent', 'KEYCODE_' + value);
const dispatch = (action) => adb('shell', 'cmd', 'media_session', 'dispatch', action);
const isForeground = () => /isForeground=true/.test(
  adb('shell', 'dumpsys', 'activity', 'services', pkg + '/com.virya.tauri_app.PlaybackControlsService'),
);
const pid = adb('shell', 'pidof', pkg);
assert.match(pid, /^\d+$/);
const port = adb('forward', 'tcp:0', 'localabstract:webview_devtools_remote_' + pid);
let browser;
let slept = false;
try {
  browser = await chromium.connectOverCDP('http://127.0.0.1:' + port, { noDefaults: true });
  const [page] = browser.contexts()[0].pages();
  page.setDefaultTimeout(12000);
  const player = page.getByRole('contentinfo', { name: 'Music player' });
  const expanded = page.getByRole('dialog', { name: 'Now playing' });
  const playButton = expanded.getByRole('button', { name: 'Play', exact: true });
  const pauseButton = expanded.getByRole('button', { name: 'Pause', exact: true });
  const drawer = page.getByRole('dialog', { name: 'Playing tracks' });
  const downloads = await page.evaluate(() =>
    window.__TAURI_INTERNALS__.invoke('library_query', {
      query: { offlineOnly: true, limit: 100 },
    }),
  );
  const sample = downloads.tracks.find((track) => track.youtubeId === sampleId);
  const next = downloads.tracks.find((track) => track.youtubeId === nextId);
  assert.ok(sample?.downloaded && next?.downloaded, 'Fixtures must both be downloaded');
  await page.goto(new URL('/library', page.url()).href);
  await page.getByRole('link', { name: 'Downloads' }).click();
  await expect(page).toHaveURL(/\/downloads$/);
  const originalUrl = page.url();
  await page.evaluate(() => {
    const play = HTMLMediaElement.prototype.play;
    window.smokeEnded = 0;
    window.smokeMediaErrors = [];
    window.addEventListener('resonance:media-error', (event) => {
      window.smokeMediaErrors.push(event.detail.message);
    });
    HTMLMediaElement.prototype.play = function () {
      window.smokeAudio = this;
      if (!this.smokeInstrumented) {
        this.smokeInstrumented = true;
        this.addEventListener('ended', () => window.smokeEnded++);
      }
      return play.call(this);
    };
  });
  const audio = () =>
    page.evaluate(() => {
      const audio = window.smokeAudio;
      return { paused: audio?.paused, position: audio?.currentTime ?? 0, ended: window.smokeEnded };
    });
  const title = (track) => player.getByText(track.title, { exact: true });
  const openButton = player.getByRole('button', { name: 'Open full player' });
  const openExpanded = () => openButton.click();
  const row = (track) =>
    ['Play', 'Resume', 'Pause']
      .map((verb) => page.getByRole('row', { name: verb + ' ' + track.title, exact: true }))
      .reduce((matches, role) => matches.or(role))
      .first();
  const search = page.getByRole('searchbox');
  await search.fill(sample.title);
  await search.blur();
  await row(sample).click();
  await expect(title(sample)).toBeVisible();
  await openExpanded();
  await seek(0);
  await expect(playButton.or(pauseButton)).toHaveCount(1);
  if (await pauseButton.count()) await pauseButton.click();
  await expanded.getByRole('button', { name: 'Close full player' }).click();
  await search.fill(next.title);
  await search.blur();
  await page
    .getByRole('button', { name: 'Actions for ' + next.title, exact: true })
    .first()
    .click();
  await page.getByRole('menuitem', { name: 'Queue Next', exact: true }).click();
  await openExpanded();
  async function repeat(mode, background = false) {
    for (let i = 0; i < 3; i++) {
      if (await expanded.getByRole('button', { name: 'Repeat ' + mode, exact: true }).count())
        return;
      const button = expanded.getByRole('button', { name: /^Repeat (off|queue|one)$/ });
      if (background) await button.evaluate((element) => element.click());
      else await button.click();
    }
    throw new Error('Could not change repeat mode');
  }
  async function seek(fraction) {
    await expanded.getByRole('slider', { name: 'Track progress' }).evaluate((input, fraction) => {
      input.value = String(Number(input.max) * fraction);
      input.dispatchEvent(new Event('input', { bubbles: true }));
      input.dispatchEvent(new Event('change', { bubbles: true }));
    }, fraction);
  }
  await repeat('off');
  if (!playbackOnly && !foregroundOnly) {
    await expanded.getByRole('button', { name: 'Toggle Queue' }).click();
    await expect(drawer).toBeFocused();
    key('BACK');
    await expect(drawer).toBeHidden();
    await expect(expanded).toBeVisible();
    assert.equal(page.url(), originalUrl);
    key('BACK');
    await expect(expanded).toBeHidden();
    assert.equal(page.url(), originalUrl);
    key('BACK');
    await expect(page).toHaveURL(/\/library$/);
    console.log('Hardware Back closes the queue drawer, then the full player, then navigates back');
  } else {
    await expanded.getByRole('button', { name: 'Close full player' }).click();
  }

  if (!backOnly) await testLockedPlayback();

  async function testLockedPlayback() {
    await openExpanded();
    await seek(0);
    await expect(playButton.or(pauseButton)).toHaveCount(1);
    if (await playButton.count()) await playButton.click();
    await expanded.getByRole('button', { name: 'Close full player' }).click();
    await expect.poll(() => adb('shell', 'cmd', 'media_session', 'list-sessions')).toContain(pkg);
    await expect.poll(isForeground).toBe(true);
    assert.ok(
      adb('shell', 'dumpsys notification | grep -F pkg=' + pkg)
        .split('\n')
        .some((line) => line.includes('NotificationRecord') && line.includes(pkg)),
      'Playback notification is posted',
    );
    key('SLEEP');
    slept = true;
    await expect
      .poll(() => adb('shell', 'dumpsys power | grep mWakefulness='))
      .toMatch(/=(Asleep|Dozing)$/);
    await expect.poll(() => page.evaluate(() => document.visibilityState)).toBe('hidden');
    dispatch('pause');
    await expect.poll(async () => (await audio()).paused).toBe(true);
    await expect(player.getByRole('button', { name: 'Play', exact: true })).toHaveCount(1);
    assert.ok(isForeground(), 'Playback service stays foreground when paused');
    await delay(16000);
    assert.ok(isForeground(), 'Playback service is still foreground after a background pause');
    const pausedAt = (await audio()).position;
    dispatch('play');
    await expect.poll(async () => (await audio()).paused).toBe(false);
    await expect.poll(async () => (await audio()).position).toBeGreaterThan(pausedAt + 0.3);
    assert.deepEqual(await page.evaluate(() => window.smokeMediaErrors), []);
    console.log('Screen off: Android paused and resumed after 16 seconds while the service stayed foreground');
    if (foregroundOnly) {
      dispatch('pause');
      return;
    }

    await openButton.evaluate((element) => element.click());
    await seek(0.6);
    await expanded.getByRole('button', { name: 'Close full player' }).evaluate((element) => element.click());
    await expect(title(next)).toHaveCount(1, { timeout: 25000 });
    await expect.poll(async () => (await audio()).position).toBeGreaterThan(0.5);
    assert.ok((await audio()).ended >= 1);
    dispatch('previous');
    await expect(title(sample)).toHaveCount(1);
    dispatch('next');
    await expect(title(next)).toHaveCount(1);
    console.log('Screen off: natural downloaded transition and Android previous/next passed');

    dispatch('previous');
    await expect(title(sample)).toHaveCount(1);
    await openButton.evaluate((element) => element.click());
    await repeat('one', true);
    const before = (await audio()).ended;
    await seek(0.6);
    await expect
      .poll(async () => (await audio()).ended, { timeout: 20000 })
      .toBeGreaterThan(before);
    await expect(expanded.getByText(sample.title, { exact: true })).toHaveCount(1);
    await expect.poll(async () => (await audio()).paused).toBe(false);
    console.log('Screen off: repeat one restarted the downloaded track');
    dispatch('pause');
    await repeat('off', true);
    await expanded
      .getByRole('button', { name: 'Close full player' })
      .evaluate((element) => element.click());
    assert.deepEqual(await page.evaluate(() => window.smokeMediaErrors), []);
  }
} finally {
  if (slept) {
    key('WAKEUP');
    adb('shell', 'wm', 'dismiss-keyguard');
  }
  await browser?.close();
  adb('forward', '--remove', 'tcp:' + port);
}
