import { expect, test, type Locator, type Page } from '@playwright/test';
import { installTauriFixture } from './tauri';
import { switchPlayerMode } from './player-mode';

const musicCover = 'https://yt3.googleusercontent.com/fixture-artwork=w544-h544-l90-rj';
const thumbnail = 'https://i.ytimg.com/vi/abcdefghijk/hqdefault.jpg';
const png = Buffer.from(
  'iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mP8/x8AAwMCAO+j5V8AAAAASUVORK5CYII=',
  'base64',
);

test.use({ reducedMotion: 'reduce' });

async function search(page: Page) {
  await page.goto('/explore');
  await page.getByRole('searchbox', { name: 'Search online' }).fill('fixture');
  await page.getByRole('button', { name: 'Search', exact: true }).click();
}

async function loaded(image: Locator, src: string) {
  await expect(image).toHaveAttribute('src', src);
  await expect
    .poll(() =>
      image.evaluate((element: HTMLImageElement) => element.complete && element.naturalWidth > 0),
    )
    .toBe(true);
}

for (const [width, status] of [
  [375, 429],
  [1024, 403],
]) {
  test(`Music cover HTTP ${status} recovers in Explore, player and queue at ${width}px`, async ({
    page,
  }) => {
    await page.setViewportSize({ width, height: 800 });
    await installTauriFixture(page, { remoteCoverUrl: musicCover });
    await page.route(musicCover, (route) => route.fulfill({ status, body: 'CDN unavailable' }));
    await page.route(thumbnail, (route) => route.fulfill({ contentType: 'image/png', body: png }));
    await search(page);
    const list = page.getByRole('list', { name: 'Track list' });
    await loaded(list.getByRole('img', { name: 'Online Fixture', exact: true }), thumbnail);
    await page.getByRole('row', { name: 'Play Online Fixture', exact: true }).click();
    const footer = page.locator('footer');
    await loaded(footer.getByRole('img', { name: 'Album art' }), thumbnail);
    await expect(footer.getByRole('button', { name: 'Pause', exact: true })).toBeVisible();
    if (width < 768) {
      await footer.getByRole('button', { name: 'Open full player' }).click();
      await loaded(footer.getByRole('img', { name: 'Album art' }), thumbnail);
    }
    await footer.getByRole('button', { name: 'Toggle Queue' }).click();
    const queue = page.getByRole('dialog', { name: 'Playing tracks' });
    await loaded(queue.getByRole('img', { name: 'Online Fixture', exact: true }), thumbnail);
    await page.keyboard.press('Escape');
    if (width < 768) {
      await expect(page.getByRole('dialog', { name: 'Now playing' })).toBeVisible();
      await footer.getByRole('button', { name: 'Close full player' }).click();
      await expect(footer.getByRole('button', { name: 'Open full player' })).toBeVisible();
    }
    await switchPlayerMode(page, 'Mini player');
    await page.setViewportSize({ width: 520, height: 260 });
    await loaded(footer.getByRole('img', { name: 'Album art' }), thumbnail);
  });
}

test('retains a working Music cover without fetching a video thumbnail', async ({ page }) => {
  await installTauriFixture(page, { remoteCoverUrl: musicCover });
  let thumbnailRequests = 0;
  await page.route(musicCover, (route) => route.fulfill({ contentType: 'image/png', body: png }));
  await page.route(thumbnail, (route) => {
    thumbnailRequests++;
    return route.abort();
  });
  await search(page);
  await loaded(page.getByRole('list', { name: 'Track list' }).getByRole('img'), musicCover);
  await page.getByRole('row', { name: 'Play Online Fixture', exact: true }).click();
  await loaded(page.locator('footer').getByRole('img', { name: 'Album art' }), musicCover);
  expect(thumbnailRequests).toBe(0);
});

test('restores artwork for non-active queue tracks in a new app document', async ({
  page,
  context,
}) => {
  const localCover = `data:image/png;base64,${png.toString('base64')}`;
  const savedCover = 'https://lh3.googleusercontent.com/uncollected-artwork=w544-h544';
  const fallback = 'https://i.ytimg.com/vi/00000000003/hqdefault.jpg';
  const fixture = {
    platform: 'windows' as const,
    trackCount: 3,
    catalogueCovers: {
      '00000000000': { local: localCover },
      '00000000001': { remote: musicCover },
    },
  };
  await installTauriFixture(page, fixture);
  await page.goto('/');
  await expect
    .poll(() => page.evaluate(() => localStorage.getItem('resonance.v1.playback')))
    .toContain('queueRevision');
  await page.evaluate(async (coverUrl) => {
    const path = '/src/lib/playback/playback-session.ts';
    const { savePlaybackQueue } = await import(/* @vite-ignore */ path);
    const tracks = ['Song 00000', 'Song 00001', 'Song 00002', 'Old snapshot', 'Saved Music cover'].map(
      (title, index) => {
        const youtubeId = String(index).padStart(11, '0');
        return {
          id: `youtube:${youtubeId}`,
          youtubeId,
          source: 'youtube',
          title,
          duration: 30,
          queueEntryId: `entry-${index}`,
          coverUrl: index === 4 ? coverUrl : undefined,
        };
      },
    );
    await savePlaybackQueue(tracks, () => ({
      currentTrack: tracks[2],
      currentTime: 0,
      volume: 50,
      isShuffled: false,
      repeatMode: 'off',
      history: [],
      wasPlaying: false,
    }));
  }, savedCover);
  await page.close();

  const reopened = await context.newPage();
  await reopened.setViewportSize({ width: 1440, height: 800 });
  await installTauriFixture(reopened, fixture);
  let localThumbnailRequests = 0;
  await reopened.route('https://i.ytimg.com/**', (route) => route.abort());
  await reopened.route('https://i.ytimg.com/vi/00000000000/**', (route) => {
    localThumbnailRequests++;
    return route.abort();
  });
  for (const url of [musicCover, fallback, savedCover]) {
    await reopened.route(url, (route) => route.fulfill({ contentType: 'image/png', body: png }));
  }
  await reopened.goto('/');
  const queue = reopened.getByRole('list', { name: 'Playing queue' });
  await expect(queue.getByRole('button', { name: 'Play Song 00002' })).toHaveAttribute(
    'aria-current',
    'true',
  );
  await loaded(queue.getByRole('img', { name: 'Song 00000', exact: true }), localCover);
  await loaded(queue.getByRole('img', { name: 'Song 00001', exact: true }), musicCover);
  await loaded(queue.getByRole('img', { name: 'Old snapshot', exact: true }), fallback);
  await loaded(queue.getByRole('img', { name: 'Saved Music cover', exact: true }), savedCover);
  expect(localThumbnailRequests).toBe(0);
  const calls = await reopened.evaluate(
    () => (window as unknown as { __calls: { command: string }[] }).__calls,
  );
  expect(calls.some(({ command }) => command === 'resolve_stream')).toBe(false);
});

test('ignores cover errors from rows removed during navigation', async ({ page }) => {
  await installTauriFixture(page, { remoteCoverUrl: musicCover });
  await page.route(musicCover, (route) => route.fulfill({ contentType: 'image/png', body: png }));
  const warnings: string[] = [];
  page.on('console', (message) => {
    if (message.type() === 'warning' && message.text().includes('derived_inert'))
      warnings.push(message.text());
  });
  await search(page);
  const cover = page.getByRole('list', { name: 'Track list' }).getByRole('img');
  await loaded(cover, musicCover);
  const previousImage = await cover.elementHandle();
  await page.getByRole('link', { name: 'Settings', exact: true }).first().click();
  await expect(cover).toHaveCount(0);
  await previousImage.evaluate((image) => image.dispatchEvent(new Event('error')));
  expect(warnings).toEqual([]);
});

test('corrupt artwork and a missing thumbnail leave stable placeholders without retry loops', async ({
  page,
}) => {
  await page.setViewportSize({ width: 1024, height: 800 });
  await installTauriFixture(page, { remoteCoverUrl: musicCover });
  let musicRequests = 0,
    thumbnailRequests = 0;
  await page.route(musicCover, (route) => {
    musicRequests++;
    return route.fulfill({ contentType: 'image/png', body: 'corrupt image bytes' });
  });
  await page.route(thumbnail, (route) => {
    thumbnailRequests++;
    return route.fulfill({ status: 404, body: 'Not found' });
  });
  await search(page);
  const list = page.getByRole('list', { name: 'Track list' });
  await expect.poll(() => thumbnailRequests).toBe(1);
  await expect(list.getByRole('img')).toHaveCount(0);
  await expect(list).toContainText('♪');
  await page.getByRole('row', { name: 'Play Online Fixture', exact: true }).click();
  const footer = page.locator('footer');
  await expect.poll(() => thumbnailRequests).toBe(2);
  await expect(footer.getByRole('img', { name: 'Album art' })).toHaveCount(0);
  await expect(footer.getByRole('button', { name: 'Pause', exact: true })).toBeVisible();
  await page.getByRole('button', { name: 'Add Online Fixture to favorites', exact: true }).click();
  await expect(
    page.getByRole('button', { name: 'Remove Online Fixture from favorites' }),
  ).toHaveAttribute('aria-pressed', 'true');
  expect(musicRequests).toBe(2);
  expect(thumbnailRequests).toBe(2);
  await footer.getByRole('button', { name: 'Toggle Queue' }).click();
  const queue = page.getByRole('dialog', { name: 'Playing tracks' });
  await expect.poll(() => thumbnailRequests).toBe(3);
  await expect(queue.locator('img')).toHaveCount(0);
  await expect(queue.getByRole('img', { name: 'In Collections' })).toBeVisible();
  await expect(
    queue.getByRole('button', { name: 'Play Online Fixture', exact: true }),
  ).toBeVisible();
  expect(musicRequests).toBe(3);
});
