import { expect, test, type Page } from '@playwright/test';
import { installTauriFixture } from './tauri';

test('Home offers Explore for a new profile', async ({ page }) => {
  await installTauriFixture(page, { trackCount: 0 });
  await page.goto('/');
  await page.getByRole('link', { name: 'Explore music' }).click();
  await expect(page).toHaveURL(/\/explore$/);
});

test('keyboard focus outlines the whole Home card and then the actions button', async ({ page }) => {
  await installTauriFixture(page, { trackCount: 3 });
  await page.goto('/');
  const card = page.getByRole('region', { name: 'Recently Added' }).getByRole('listitem').first();
  const play = card.getByRole('button', { name: /Play/ });
  const actions = card.getByRole('button', { name: /Actions for/ });
  await actions.focus();
  await page.keyboard.press('Shift+Tab');
  await expect(play).toBeFocused();
  await expect(card).toHaveCSS('outline-style', 'solid');
  await expect(play).toHaveCSS('outline-style', 'none');
  await page.keyboard.press('Tab');
  await expect(actions).toBeFocused();
  await expect(actions).toHaveCSS('outline-style', 'solid');
  await expect(card).toHaveCSS('outline-style', 'none');
});

test('Home suggests saved tracks without changing playback until a track is chosen', async ({ page }) => {
  await installTauriFixture(page, { trackCount: 3 });
  await page.goto('/');
  const saved = page.getByRole('region', { name: 'Recently Added' });
  await expect(saved.getByRole('listitem')).toHaveCount(3);
  await expect(page.getByRole('button', { name: /Resume playback/ })).toHaveCount(0);
  await saved.getByRole('button', { name: 'Play Song 00000' }).click();
  const player = page.getByRole('contentinfo', { name: 'Music player' });
  await expect(player.getByRole('button', { name: 'Pause', exact: true })).toBeVisible();
  await expect(page.getByText('Now playing', { exact: true })).toHaveCount(0);
  await expect(saved.getByRole('button', { name: 'Play Song 00000' })).toHaveCount(0);
  await player.getByRole('button', { name: 'Pause', exact: true }).click();
  await expect(player.getByRole('button', { name: 'Play', exact: true })).toBeEnabled();
  await expect(page.getByRole('button', { name: /Resume playback/ })).toHaveCount(0);
});

test('switching from Jump back in updates the playing queue and seek bar with the new audio', async ({ page }) => {
  await page.setViewportSize({ width: 1920, height: 900 });
  const first = '00000000000';
  const second = '00000000001';
  await installTauriFixture(page, { platform: 'windows', trackCount: 3, downloadedTrackIds: [first, second],
    playbackDurations: { [first]: 60, [second]: 40 } });
  // Visit two tracks so the switch exercises the Jump back in shelf.
  await page.goto('/collections');
  await page.getByRole('row', { name: 'Play Song 00001', exact: true }).dblclick();
  const player = page.getByRole('contentinfo', { name: 'Music player' });
  await expect(player.getByRole('heading', { name: 'Song 00001' })).toBeVisible();
  await page.getByRole('row', { name: 'Play Song 00000', exact: true }).dblclick();
  await expect(player.getByRole('heading', { name: 'Song 00000' })).toBeVisible();
  await player.getByRole('button', { name: 'Repeat off', exact: true }).click();
  const slider = player.getByRole('slider', { name: 'Track progress' });
  await slider.fill('16');
  await slider.blur();
  await expect.poll(async () => Number(await slider.inputValue())).toBeGreaterThan(16);
  await page.getByRole('link', { name: 'Home', exact: true }).click();
  const recent = page.getByRole('region', { name: 'Jump back in' });
  const queue = page.getByRole('list', { name: 'Playing queue' });
  let releaseAudio!: () => void;
  const audioGate = new Promise<void>((resolve) => { releaseAudio = resolve; });
  await page.route(`**/fixture-${second}.wav`, async (route) => {
    await audioGate;
    await route.fallback();
  });
  try {
    await recent.getByRole('button', { name: 'Play Song 00001', exact: true }).click();
    await expect(player.getByRole('button', { name: 'Preparing audio' })).toBeVisible();
    await expect(player.getByRole('heading', { name: 'Song 00000' })).toBeVisible();
    await expect(slider).toHaveAttribute('max', '60');
    expect(Number(await slider.inputValue())).toBeGreaterThan(16);
    await expect(queue.getByRole('button', { name: 'Play Song 00000', exact: true })).toHaveAttribute('data-current', 'true');
    await expect(queue.getByRole('button', { name: 'Play Song 00001', exact: true })).toHaveCount(0);
    const saved = page.getByRole('region', { name: 'Recently Added' });
    await saved.getByRole('button', { name: 'Actions for Song 00002', exact: true }).click();
    await page.getByRole('menuitem', { name: 'Queue Last', exact: true }).click();
  } finally {
    releaseAudio();
  }
  await expect(player.getByRole('heading', { name: 'Song 00001' })).toBeVisible();
  await expect(player.getByRole('button', { name: 'Repeat queue', exact: true })).toBeVisible();
  await expect(slider).toHaveAttribute('max', '40');
  await expect.poll(async () => Number(await slider.inputValue())).toBeLessThan(5);
  await expect(queue.getByRole('button', { name: 'Play Song 00001', exact: true })).toHaveAttribute('data-current', 'true');
  await expect(queue.getByRole('button', { name: 'Play Song 00002', exact: true })).toBeVisible();
});

test('Home and the mounted player share one playback session across Vite module versions', async ({ page }) => {
  await page.setViewportSize({ width: 1920, height: 900 });
  const first = '00000000000';
  const second = '00000000001';
  await installTauriFixture(page, { platform: 'windows', trackCount: 2, downloadedTrackIds: [first, second],
    playbackDurations: { [first]: 60, [second]: 40 } });
  await page.addInitScript(() => {
    const elements = new Set<HTMLMediaElement>();
    const play = HTMLMediaElement.prototype.play;
    HTMLMediaElement.prototype.play = function () {
      elements.add(this);
      return play.call(this);
    };
    Object.assign(window, {
      activeSources: () => [...elements].filter((audio) => !audio.paused && audio.currentSrc)
        .map((audio) => new URL(audio.currentSrc).pathname),
    });
  });
  const activeSources = () => page.evaluate(() => (window as unknown as { activeSources(): string[] }).activeSources());
  // A route requested after a hot update can receive timestamped imports while the shell
  // still uses the originally imported module URLs.
  const revision = Date.now();
  const withRevision = (code: string, module: 'queue' | 'player') => code.replace(
    new RegExp(`(from "/src/lib/playback/${module}\\.svelte\\.ts)(?:\\?[^"\\n]*)?"`),
    `$1?t=${revision}"`,
  );
  await page.route('**/src/lib/recommendation/HomeTracks.svelte', async (route) => {
    const response = await route.fetch();
    await route.fulfill({ response, body: withRevision(await response.text(), 'queue') });
  });
  let servedRevisedQueue = false;
  await page.route(`**/src/lib/playback/queue.svelte.ts?t=${revision}`, async (route) => {
    const response = await route.fetch();
    await route.fulfill({ response, body: withRevision(await response.text(), 'player') });
    servedRevisedQueue = true;
  });

  const player = page.getByRole('contentinfo', { name: 'Music player' });
  const queue = page.getByRole('list', { name: 'Playing queue' });
  await page.goto('/collections');
  await page.getByRole('row', { name: 'Play Song 00001', exact: true }).dblclick();
  await expect(player.getByRole('heading', { name: 'Song 00001' })).toBeVisible();
  await expect(player.getByRole('button', { name: 'Pause', exact: true })).toBeEnabled();
  await expect.poll(activeSources).toEqual([`/fixture-${second}.wav`]);
  await page.getByRole('row', { name: 'Play Song 00000', exact: true }).dblclick();
  await expect.poll(activeSources).toEqual([`/fixture-${first}.wav`]);
  await expect(player.getByRole('heading', { name: 'Song 00000' })).toBeVisible();
  await page.getByRole('link', { name: 'Home', exact: true }).click();
  await page.getByRole('region', { name: 'Jump back in' })
    .getByRole('button', { name: 'Play Song 00001', exact: true }).click();
  expect(servedRevisedQueue).toBe(true);
  await expect.poll(activeSources, { timeout: 5_000 }).toEqual([`/fixture-${second}.wav`]);
  await expect(player.getByRole('heading', { name: 'Song 00001' })).toBeVisible();
  await expect(player.getByRole('slider', { name: 'Track progress' })).toHaveAttribute('max', '40');
  await expect(queue.getByRole('button', { name: 'Play Song 00001', exact: true }))
    .toHaveAttribute('data-current', 'true');
  await expect(queue.getByRole('button', { name: 'Play Song 00000', exact: true })).toHaveCount(0);
  const sharedPlayer = await page.evaluate(async (timestamp) => {
    const path = '/src/lib/playback/player.svelte.ts';
    const original = await import(path);
    const revised = await import(`${path}?t=${timestamp}`);
    return original.player === revised.player;
  }, revision);
  expect(sharedPlayer).toBe(true);
});

test('Home appends unique radio discoveries and starts one fresh batch on relaunch', async ({ page }) => {
  await page.setViewportSize({ width: 375, height: 720 });
  await installTauriFixture(page, { platform: 'android', trackCount: 0 });
  await page.addInitScript(() => {
    const track = (index: number, title: string, inLibrary = false) => {
      const id = `song${String(index).padStart(7, '0')}`;
      return { id, youtubeId: id, title, inLibrary, duration: 90, source: 'youtube' };
    };
    const pages = Array.from({ length: 10 }, (_, index) => [
      track(index, '').id,
      [track(10, 'Shared recommendation'), track(11, 'Saved track', true), track(20 + index, `Discovery ${index}`)],
    ]);
    sessionStorage.setItem('fixture-home-discovery', JSON.stringify(Object.fromEntries(pages)));
  });
  const requests = () => page.evaluate(() => (window as unknown as {
    __calls: { command: string; args: { youtubeId: string; continuation: string | null; interactive: boolean } }[];
  }).__calls.filter(({ command }) => command === 'online_radio').map(({ args }) => args));
  await page.goto('/explore');
  await expect.poll(requests).toHaveLength(1);
  await page.getByRole('link', { name: 'Home', exact: true }).click();
  const shelf = page.getByRole('region', { name: 'You Might Like These' });
  const more = shelf.getByRole('button', { name: 'Load More' });
  await expect(shelf.getByRole('listitem')).toHaveCount(2);
  for (let count = 3; count <= 11; count++) {
    await more.click();
    await expect(shelf.getByRole('listitem')).toHaveCount(count);
  }
  await expect(more).toHaveCount(0);
  await expect(shelf.getByRole('button', { name: 'Play Saved track' })).toHaveCount(0);
  await expect(shelf.getByRole('button', { name: 'Play Shared recommendation' })).toHaveCount(1);
  const radioRequests = await requests();
  expect(radioRequests).toHaveLength(10);
  expect(radioRequests[0].interactive).toBe(false);
  expect(radioRequests.slice(1).every((request) => request.interactive)).toBe(true);
  expect(new Set(radioRequests.map(({ youtubeId }) => youtubeId)).size).toBe(10);
  expect(radioRequests.every(({ continuation }) => continuation === null)).toBe(true);
  await page.getByRole('link', { name: 'Explore', exact: true }).click();
  await page.getByRole('link', { name: 'Home', exact: true }).click();
  await expect(shelf.getByRole('listitem')).toHaveCount(11);
  expect(await requests()).toEqual(radioRequests);
  await page.reload();
  await expect(shelf.getByRole('listitem')).toHaveCount(2);
  expect(await requests()).toHaveLength(1);
});

test('weekly listening shows multiple ranked genre tags and their coverage on mobile', async ({ page }) => {
  await page.setViewportSize({ width: 320, height: 640 });
  await installTauriFixture(page, { platform: 'android', trackCount: 0 });
  await page.addInitScript(() => {
    sessionStorage.setItem('fixture-home-listening', JSON.stringify({
      onRepeat: [],
      rediscover: [],
      week: {
        current: { listenedMs: 540_000, uniqueTracks: 8, activeDays: 2 },
        completedDays: { listenedMs: 360_000, uniqueTracks: 5, activeDays: 1 },
        previous: { listenedMs: 420_000, uniqueTracks: 6, activeDays: 1 },
      },
    }));
    sessionStorage.setItem('fixture-home-taste', JSON.stringify({
      genre: { labels: ['Pop Rock', 'Dark Folk', 'Melancholic Pop Folk'], coveragePercent: 63 }, mood: null,
    }));
  });
  await page.goto('/');
  const weekly = page.getByRole('region', { name: 'Your Listening This Week' });
  await expect(weekly.getByText('9m', { exact: true })).toBeVisible();
  await expect(weekly.getByText(/6m this week vs\s*7m/)).toBeVisible();
  const genres = weekly.getByRole('list', { name: 'Top genres' });
  await expect(genres.getByRole('listitem')).toHaveText(['Pop Rock', 'Dark Folk', 'Melancholic Pop Folk']);
  await expect(weekly.getByText('63% of listening had genre tags')).toBeVisible();
  await expect(weekly.getByRole('list', { name: 'Top audio moods' })).toHaveCount(0);
  const bounds = (await genres.boundingBox())!;
  expect(bounds.x + bounds.width).toBeLessThanOrEqual(320);
});

test('opening a mix preserves playback and Play Mix uses the normal queue order', async ({ page }) => {
  await page.setViewportSize({ width: 1920, height: 850 });
  await installTauriFixture(page, { platform: 'windows', trackCount: 6, localRecommendations: true, homeMixDelay: 25 });
  await page.goto('/');
  const mix = page.getByRole('button', { name: /Pop Rock Mix/ });
  const queue = page.getByRole('list', { name: 'Playing queue' });
  const dialog = page.getByRole('dialog', { name: 'Pop Rock Mix' });
  await mix.click();
  await expect(dialog.getByRole('listitem')).toHaveCount(3);
  await expect(queue.getByRole('listitem')).toHaveCount(0);
  await dialog.getByRole('button', { name: 'Play Mix', exact: true }).click();
  await expect(queue.getByRole('listitem')).toHaveCount(3);
  await expect(queue.getByRole('button', { name: 'Play Song 00001' })).toHaveAttribute('data-current', 'true');
  await expect(mix).toContainText('2 tracks');
  await mix.click();
  await expect(dialog.getByRole('button', { name: /Queue (Next|Last)/ })).toHaveCount(0);
  await page.keyboard.press('Escape');
  await page.getByRole('link', { name: 'Settings' }).click();
  await page.getByRole('link', { name: 'Recommendation System' }).click();
  await page.getByRole('switch', { name: 'Enable Offline Recommendations' }).click();
  await expect(page.getByRole('switch', { name: 'Enable Offline Recommendations' })).not.toBeChecked();
  await page.getByRole('link', { name: 'Home', exact: true }).click();
  await expect(mix).toHaveCount(0);
  await expect(queue.getByRole('listitem')).toHaveCount(3);
});

test('reopening a saved mix drops tracks that are no longer eligible in place', async ({ page }) => {
  await installTauriFixture(page, { trackCount: 6, localRecommendations: true, homeMixDelay: 25 });
  await page.goto('/');
  const mix = page.getByRole('button', { name: /Pop Rock Mix/ });
  await expect(mix).toContainText('3 tracks');
  await page.evaluate(() => sessionStorage.setItem('fixture-home-unavailable', JSON.stringify(['00000000002'])));
  await mix.click();
  const dialog = page.getByRole('dialog', { name: 'Pop Rock Mix' });
  const list = dialog.getByRole('listitem');
  await expect(list).toHaveCount(2);
  await expect(list.nth(0)).toContainText('Song 00001');
  await expect(list.nth(1)).toContainText('Song 00003');
  await page.keyboard.press('Escape');
  await expect(mix).toContainText('2 tracks');
});

for (const width of [320, 375, 768, 1024, 1920]) {
  test(`Home mix is keyboard-accessible and fits at ${width}px`, async ({ page }) => {
    await page.setViewportSize({ width, height: 640 });
    await installTauriFixture(page, { platform: width < 768 ? 'android' : 'windows', trackCount: 6, localRecommendations: true, homeMixDelay: 25 });
    await page.goto('/');
    const button = page.getByRole('button', { name: /Pop Rock Mix/ });
    await button.focus();
    await page.keyboard.press('Enter');
    const dialog = page.getByRole('dialog', { name: 'Pop Rock Mix' });
    await expect(dialog.getByRole('button', { name: 'Play Mix' })).toBeFocused();
    const bounds = (await dialog.boundingBox())!;
    expect(bounds.x).toBeGreaterThanOrEqual(0);
    expect(bounds.x + bounds.width).toBeLessThanOrEqual(width + 1);
    await page.keyboard.press('Escape');
    await expect(dialog).toHaveCount(0);
    await expect(button).toBeFocused();
  });
}

async function openMixRail(page: Page) {
  await page.setViewportSize({ width: 320, height: 640 });
  await installTauriFixture(page, { platform: 'android', trackCount: 6, localRecommendations: true });
  await page.addInitScript(() => {
    const tracks = Array.from({ length: 6 }, (_, index) => {
      const youtubeId = String(index).padStart(11, '0');
      return { id: 'youtube:' + youtubeId, youtubeId, title: 'Song ' + index, artist: 'Artist' };
    });
    sessionStorage.setItem('fixture-home-mixes', JSON.stringify(['Pop', 'Folk', 'Rock'].map((theme, index) => ({
      id: theme, theme, anchors: [tracks[index]], tracks: [tracks[index + 3]],
    }))));
  });
  await page.goto('/');
  return page.getByRole('region', { name: 'Made for You' });
}

test('a disappearing mix releases the dialog so another card opens with the keyboard', async ({ page }) => {
  const shelf = await openMixRail(page);
  await shelf.getByRole('button', { name: /Pop/ }).click();
  const dialog = page.getByRole('dialog', { name: 'Pop' });
  await expect(dialog.getByText(/Song 00003/)).toBeVisible();
  await page.evaluate(() => sessionStorage.setItem('fixture-home-unavailable', JSON.stringify(['00000000003'])));
  await dialog.getByRole('button', { name: 'Play Mix' }).click();
  await expect(dialog).toHaveCount(0);
  await shelf.getByRole('button', { name: /Folk/ }).press('Enter');
  await expect(page.getByRole('dialog', { name: 'Folk' })).toBeVisible();
});

test('mobile Home keeps multiple mixes in a single rail and opens the chosen mix', async ({ page }) => {
  const shelf = await openMixRail(page);
  const next = shelf.getByRole('button', { name: 'Next mix' });
  const previous = shelf.getByRole('button', { name: 'Previous mix' });
  await expect(previous).toBeDisabled();
  await next.click();
  await expect(shelf.getByRole('button', { name: /Folk/ })).toBeInViewport({ ratio: 0.9 });
  await next.click();
  await expect(next).toBeDisabled();
  await previous.click();
  await expect(shelf.getByRole('button', { name: /Folk/ })).toBeInViewport({ ratio: 0.9 });
  await shelf.getByRole('button', { name: /Folk/ }).click();
  await expect(page.getByRole('dialog', { name: 'Folk' })).toBeVisible();
});

test('dragging a mix moves one card without opening it', async ({ page }) => {
  const shelf = await openMixRail(page);
  const pop = shelf.getByRole('button', { name: /Pop/ });
  const folk = shelf.getByRole('button', { name: /Folk/ });
  await pop.hover();
  const box = (await pop.boundingBox())!;
  const y = box.y + box.height / 2;
  await page.mouse.down();
  await page.mouse.move(box.x + 20, y, { steps: 8 });
  await page.mouse.up();
  await expect(folk).toBeInViewport({ ratio: 0.99 });
  await expect(page.getByRole('dialog')).toHaveCount(0);
  await page.mouse.down();
  await page.mouse.move(box.x + box.width - 20, y, { steps: 8 });
  await page.mouse.up();
  await expect(pop).toBeInViewport({ ratio: 0.99 });
  await expect(page.getByRole('dialog')).toHaveCount(0);
});

test.describe('touch navigation', () => {
  test.use({ hasTouch: true, isMobile: true });
  test('tap opens the mix', async ({ page }) => {
    const shelf = await openMixRail(page);
    await shelf.getByRole('button', { name: /Pop/ }).tap();
    await expect(page.getByRole('dialog', { name: 'Pop' })).toBeVisible();
  });

  test('swipe to the next mix without opening it, then open it with one tap', async ({ page }) => {
    const shelf = await openMixRail(page);
    const pop = shelf.getByRole('button', { name: /Pop/ });
    await expect(pop).toBeVisible();
    const box = (await pop.boundingBox())!;
    const session = await page.context().newCDPSession(page);
    const y = box.y + box.height / 2;
    for (let step = 0; step <= 10; step++) {
      await session.send('Input.dispatchTouchEvent', {
        type: step ? 'touchMove' : 'touchStart',
        touchPoints: [{ x: box.x + box.width * (0.9 - step * 0.08), y }],
      });
    }
    await session.send('Input.dispatchTouchEvent', { type: 'touchEnd', touchPoints: [] });
    const folk = shelf.getByRole('button', { name: /Folk/ });
    await expect(folk).toBeInViewport({ ratio: 1 });
    await expect(page.getByRole('dialog')).toHaveCount(0);
    await session.detach();
    await folk.tap();
    await expect(page.getByRole('dialog', { name: 'Folk' })).toBeVisible();
  });
});
