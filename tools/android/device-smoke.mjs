import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { setTimeout as delay } from 'node:timers/promises';
import { parseArgs } from 'node:util';
import { chromium, expect } from '@playwright/test';

const { values } = parseArgs({
  options: {
    count: { type: 'string' },
    sample: { type: 'string' },
    resume: { type: 'boolean' },
    radio: { type: 'string' },
  },
});
const expectedCount = Number(values.count);
assert.ok(
  Number.isSafeInteger(expectedCount) && expectedCount >= 0,
  'Pass --count with the expected Collections size',
);
assert.ok(!values.resume || values.sample, 'Pass --sample with --resume');

const pkg = 'com.virya.tauri_app.debug';
const adb = (...args) => execFileSync('adb', args, { encoding: 'utf8' }).trim();
const pid = adb('shell', 'pidof', pkg);
const port = adb('forward', 'tcp:0', `localabstract:webview_devtools_remote_${pid}`);
let browser;
try {
  browser = await chromium.connectOverCDP(`http://127.0.0.1:${port}`);
  const [context] = browser.contexts();
  const [page] = context.pages();
  const navigation = page.getByRole('navigation', { name: 'Bottom navigation' });
  await expect(navigation).toBeVisible({ timeout: 15_000 });
  await expect(page.getByLabel('Title bar')).toHaveCount(0);

  function invoke(name, args = {}) {
    return Promise.race([
      page.evaluate(({ name, args }) => window.__TAURI_INTERNALS__.invoke(name, args), {
        name,
        args,
      }),
      delay(25_000, undefined, { ref: false }).then(() => {
        throw new Error(`Android IPC timed out for ${name}`);
      }),
    ]);
  }

  assert.equal(await invoke('app_platform'), 'android');
  const query = (query) => invoke('library_query', { query });
  assert.equal((await query({ limit: 1 })).total, expectedCount);
  if (expectedCount) {
    const last = await query({ offset: expectedCount - 1, limit: 1 });
    assert.equal(last.tracks.length, 1);
    assert.ok((await query({ scope: 'favorites', limit: 1 })).total <= expectedCount);
    assert.ok(Array.isArray(await invoke('playlist_catalogue')));
  }
  console.log('Android IPC, mobile navigation, and catalogue queries passed');

  if (values.sample) {
    const offline = await query({ offlineOnly: true, limit: 100 });
    const sample = offline.tracks.find((track) => track.youtubeId === values.sample);
    assert.ok(sample?.downloaded, 'The sample must be among the first 100 downloaded tracks');
    const player = page.getByRole('contentinfo', { name: 'Music player' });
    if (values.resume) {
      await expect(player.getByText(sample.title, { exact: true })).toBeVisible({
        timeout: 15_000,
      });
      await expect(player.getByRole('button', { name: 'Play', exact: true })).toBeVisible();
      await player.getByRole('button', { name: 'Open full player' }).click();
      await page
        .getByRole('dialog', { name: 'Now playing' })
        .getByRole('button', { name: 'Toggle Queue' })
        .click();
      await expect(
        page
          .getByRole('dialog', { name: 'Playing tracks' })
          .getByText(sample.title, { exact: true }),
      ).toBeVisible();
      console.log('Paused playback and queue restored');
    } else {
      const recommendations = await invoke('recommendation_local', {
        seed: values.sample,
        excluded: [],
        online: true,
      });
      assert.ok(
        recommendations.tracks.length > 0,
        'The fixture should have local recommendations enabled and imported embeddings',
      );

      await navigation.getByRole('link', { name: 'Library' }).click();
      await page.getByRole('link', { name: 'Collections' }).click();
      await page.getByRole('searchbox', { name: /search/i }).fill(sample.title);
      await page.evaluate(() => {
        const play = HTMLMediaElement.prototype.play;
        HTMLMediaElement.prototype.play = function () {
          window.resonanceSmokeAudio = this;
          return play.call(this);
        };
      });
      const playRow = page.getByRole('row', { name: `Play ${sample.title}`, exact: true });
      const resumeRow = page.getByRole('row', { name: `Resume ${sample.title}`, exact: true });
      await playRow.or(resumeRow).first().click();

      await expect(player.getByRole('button', { name: 'Pause', exact: true })).toBeVisible({
        timeout: 15_000,
      });
      const media = () =>
        page.evaluate(() => {
          const audio = window.resonanceSmokeAudio;
          return (
            audio?.currentSrc && {
              position: audio.currentTime,
              duration: audio.duration,
              loopback: new URL(audio.currentSrc).hostname === '127.0.0.1',
            }
          );
        });
      await expect.poll(async () => (await media())?.position ?? 0).toBeGreaterThan(0.5);
      assert.equal((await media()).loopback, true);
      await player.getByRole('button', { name: 'Open full player' }).click();
      const expanded = page.getByRole('dialog', { name: 'Now playing' });
      await expanded.getByRole('slider').evaluate((input) => {
        input.value = String(Number(input.max) * 0.45);
        input.dispatchEvent(new Event('input', { bubbles: true }));
        input.dispatchEvent(new Event('change', { bubbles: true }));
      });
      await expect
        .poll(async () => {
          const { position, duration } = await media();
          return position / duration;
        })
        .toBeGreaterThan(0.4);
      await expanded.getByRole('button', { name: 'Pause', exact: true }).click();
      await expect(expanded.getByRole('button', { name: 'Play', exact: true })).toBeVisible();
      console.log(
        `Downloaded playback, seek, pause, and ${recommendations.tracks.length} local recommendations passed`,
      );
    }
  }
  if (values.radio) {
    const radio = await invoke('online_radio', { youtubeId: values.radio });
    assert.ok(radio.tracks.length > 0);
    console.log(`YouTube Music radio returned ${radio.tracks.length} tracks via native HTTPS`);
  }
} finally {
  await browser?.close();
  adb('forward', '--remove', `tcp:${port}`);
}
