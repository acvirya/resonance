import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { randomUUID } from 'node:crypto';
import { setTimeout as delay } from 'node:timers/promises';
import { parseArgs } from 'node:util';
import { chromium, expect } from '@playwright/test';

const { values } = parseArgs({
  options: {
    count: { type: 'string' },
    sample: { type: 'string' },
    resume: { type: 'boolean' },
    radio: { type: 'string' },
    online: { type: 'boolean' },
    download: { type: 'string' },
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

  function invoke(name, args = {}, timeout = 25_000) {
    return Promise.race([
      page.evaluate(({ name, args }) => window.__TAURI_INTERNALS__.invoke(name, args), {
        name,
        args,
      }),
      delay(timeout, undefined, { ref: false }).then(() => {
        throw new Error(`Android IPC timed out for ${name}`);
      }),
    ]);
  }

  const player = page.getByRole('contentinfo', { name: 'Music player' });
  const pause = () => player.getByRole('button', { name: 'Pause', exact: true });
  await page.evaluate(() => {
    const play = HTMLMediaElement.prototype.play;
    HTMLMediaElement.prototype.play = function () {
      window.resonanceSmokeAudio = this;
      return play.call(this);
    };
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

  async function playTrack(title) {
    const playRow = page.getByRole('row', { name: `Play ${title}`, exact: true });
    const resumeRow = page.getByRole('row', { name: `Resume ${title}`, exact: true });
    await playRow.or(resumeRow).first().click({ timeout: 60_000 });
    await expect(pause()).toBeVisible({ timeout: 100_000 });
    await expect
      .poll(async () => (await media())?.position ?? 0, { timeout: 15_000 })
      .toBeGreaterThan(0.5);
    assert.equal((await media()).loopback, true);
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
      await playTrack(sample.title);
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
      await expanded.getByRole('button', { name: 'Close full player' }).click();
    }
  }
  if (values.radio) {
    const radio = await invoke('online_radio', { youtubeId: values.radio });
    assert.ok(radio.tracks.length > 0);
    console.log(`YouTube Music radio returned ${radio.tracks.length} tracks via native HTTPS`);
  }

  if (values.online) {
    const online = (name, args) => invoke(name, args, 100_000);
    const tools = await invoke('online_status');
    assert.match(tools.newpipe?.Ok ?? '', /^NewPipeExtractor /);
    assert.equal(tools.ytDlp, undefined);
    assert.equal(tools.ffmpeg, undefined);

    const query = 'Rick Astley Never Gonna Give You Up';
    const youtubeId = 'dQw4w9WgXcQ';
    const first = await online('search_online', { query });
    const track = first.tracks.find((item) => item.youtubeId === youtubeId);
    assert.ok(track?.title && first.nextOffset > 0);
    const next = await online('search_online', { query, offset: first.nextOffset });
    assert.ok(next.tracks.some((item) => !first.tracks.some((row) => row.id === item.id)));

    const artists = await online('search_online_artists', { query: '湊あくあ' });
    const japanese = artists.artists.find((artist) => /湊あくあ/.test(artist.name));
    assert.ok(japanese, 'Artist results must preserve Japanese characters');
    const catalogue = await online('online_artist_tracks', {
      channelId: japanese.id,
      source: japanese.source,
      offset: 0,
    });
    assert.ok(catalogue.tracks.length > 0);
    const metadata = await online('online_metadata', { youtubeId });
    assert.equal(metadata.youtubeId, youtubeId);
    assert.ok(metadata.title && metadata.artist);

    const stream = await online('resolve_stream', { youtubeId, bypassCache: true });
    assert.equal(stream.provider, 'newpipe');
    assert.equal(new URL(stream.url).hostname, '127.0.0.1');
    await navigation.getByRole('link', { name: 'Explore' }).click();
    await page.getByRole('tab', { name: 'Tracks', exact: true }).click();
    const search = page.getByRole('searchbox', { name: 'Search online' });
    await search.fill(query);
    await search.press('Enter');
    await playTrack(metadata.title);
    await pause().click();
    console.log(
      'Android extractor, search pagination, Japanese artist catalogue, metadata and Explore playback passed',
    );
  }

  if (values.download) {
    const youtubeId = values.download;
    const ids = [youtubeId];
    const { tracks } = await query({ offlineOnly: true, limit: 100 });
    let track = tracks.find((item) => item.youtubeId === youtubeId);
    if (!track) {
      const candidates = await invoke('library_tracks', { ids });
      track = candidates.find((item) => item?.youtubeId === youtubeId);
      assert.ok(track?.inLibrary, 'The download fixture must be in Collections');
      assert.ok(
        track.duration > 0 && track.duration <= 120,
        'Use a fixture at most two minutes long',
      );
      assert.deepEqual(
        await invoke('available_audio_ids', { ids }),
        [],
        'Use an uncached download fixture',
      );
      const saved = await invoke(
        'download_track',
        { jobId: randomUUID(), youtubeId, metadataSnapshot: track },
        120_000,
      );
      assert.ok(saved.downloaded && saved.fileSize > 0);
      console.log('NewPipe download and managed storage publication passed');
    }
    assert.deepEqual(await invoke('available_audio_ids', { ids }), ids);
    const offline = await invoke('resolve_stream', { youtubeId, offlineOnly: true });
    assert.equal(offline.provider, null);
    assert.equal(new URL(offline.url).hostname, '127.0.0.1');
    await page.evaluate(() => {
      Object.defineProperty(navigator, 'onLine', { configurable: true, value: false });
      window.dispatchEvent(new Event('offline'));
    });
    try {
      await navigation.getByRole('link', { name: 'Library' }).click();
      await page.getByRole('link', { name: 'Downloads' }).click();
      await page.getByRole('tab', { name: 'Downloaded', exact: true }).click();
      await page.getByRole('searchbox', { name: /search/i }).fill(track.title);
      await playTrack(track.title);
      await pause().click();
    } finally {
      await page.evaluate(() => {
        delete navigator.onLine;
        window.dispatchEvent(new Event(navigator.onLine ? 'online' : 'offline'));
      });
    }
    console.log('Downloaded audio played in offline-only mode with the WebView offline signal');
  }
} finally {
  await browser?.close();
  adb('forward', '--remove', `tcp:${port}`);
}
