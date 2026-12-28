import { expect, test } from '@playwright/test';
import { installTauriFixture } from './tauri';
import { swipe } from './swipe';

test.use({ hasTouch: true, reducedMotion: 'reduce' });

test('Android Back dismisses the queue before the full player or the underlying route', async ({ page }) => {
  await page.setViewportSize({ width: 393, height: 800 });
  await installTauriFixture(page, { platform: 'android', trackCount: 3 });
  await page.addInitScript(() => {
    const app = window as unknown as {
      __TAURI_INTERNALS__: { invoke: (command: string, args: Record<string, unknown>) => Promise<unknown> };
      resonanceMedia: { postMessage: (message: string) => void };
      hardwareBack?: () => void;
    };
    app.resonanceMedia = { postMessage() {} };
    const invoke = app.__TAURI_INTERNALS__.invoke;
    app.__TAURI_INTERNALS__.invoke = async (command, args) => {
      if (command === 'plugin:app|register_listener') {
        const handler = args.handler as { onmessage: (data: { canGoBack: boolean }) => void };
        app.hardwareBack = () => handler.onmessage({ canGoBack: true });
        return;
      }
      return invoke(command, args);
    };
  });
  await page.goto('/library');
  await page.getByRole('link', { name: 'Collections' }).click();
  await page.getByRole('row', { name: 'Play Song 00000', exact: true }).click();
  await page.getByRole('button', { name: 'Open full player' }).click();
  await page.getByRole('button', { name: 'Toggle Queue' }).click();
  const drawer = page.getByRole('dialog', { name: 'Playing tracks' });
  const expanded = page.getByRole('dialog', { name: 'Now playing' });
  const back = () => page.evaluate(() => (window as unknown as { hardwareBack: () => void }).hardwareBack());
  await expect(drawer).toBeFocused();
  await back();
  await expect(drawer).toBeHidden();
  await expect(expanded).toBeVisible();
  await expect(page).toHaveURL(/\/collections$/);
  await back();
  await expect(expanded).toBeHidden();
  await expect(page).toHaveURL(/\/collections$/);
  await back();
  await expect(page).toHaveURL(/\/library$/);
});

for (const width of [320, 375, 768, 1024, 1920]) {
  test(`queue uses a dismissible ${width < 768 ? 'bottom sheet' : 'side drawer'} below the title bar at ${width}px`, async ({
    page,
  }, testInfo) => {
    await page.setViewportSize({ width, height: width === 320 ? 480 : 800 });
    await installTauriFixture(page, { radioPages: [['Radio suggestion']] });
    await page.goto('/collections');
    await page.getByRole('row', { name: 'Play YouTube Fixture', exact: true }).click();
    if (width < 768) await page.getByRole('button', { name: 'Open full player' }).click();
    await page.getByRole('button', { name: 'Toggle Queue' }).click();
    const dialog = page.getByRole('dialog', { name: 'Playing tracks', exact: true });
    await expect(page.getByRole('searchbox', { name: 'Search queue' })).not.toBeFocused();
    await expect(dialog.getByRole('button', { name: 'Play Radio suggestion from Up Next' }))
      .toBeInViewport();
    await expect(page.getByRole('button', { name: 'Close Queue', exact: true })).toHaveCount(0);
    const trash = dialog.getByRole('button', { name: 'Clear Queue' });
    await expect(trash).toHaveText('');
    const indicator = dialog.getByRole('button', { name: 'Close playing tracks' });
    await expect(indicator).toBeVisible({ visible: width < 768 });
    // Wait for the entrance transition to settle before checking exact geometry.
    await expect
      .poll(async () =>
        Math.round((await dialog.boundingBox())!.y + (await dialog.boundingBox())!.height),
      )
      .toBe(page.viewportSize()!.height);
    const bounds = (await dialog.boundingBox())!;
    expect(bounds.y).toBeGreaterThanOrEqual(44);
    if (width < 768) {
      expect(bounds.x).toBe(0);
      expect(bounds.width).toBe(width);
      expect(bounds.y).toBeGreaterThan(68);
    } else {
      expect(bounds.y).toBe(44);
      expect(bounds.width).toBeCloseTo(384, 2);
      expect(bounds.x).toBeCloseTo(width - 384, 2);
    }
    expect((await page.locator('.drawer-layer').boundingBox())!.y).toBe(44);
    if (width < 768) {
      await expect(page.locator('footer.expanded')).toHaveCount(1);
      await expect(page.locator('footer').locator('..')).toHaveAttribute('inert', '');
    } else
      expect(
        await page.getByRole('banner', { name: 'Title bar' }).evaluate((element) => {
          const rect = element.getBoundingClientRect();
          return element.contains(document.elementFromPoint(rect.right - 22, rect.top + 22));
        }),
      ).toBe(true);
    await testInfo.attach(`drawer-${width}`, {
      body: await page.screenshot(),
      contentType: 'image/png',
    });
    await page
      .getByRole('button', { name: 'Dismiss playing tracks' })
      .click({ position: { x: 5, y: 5 } });
    await expect(dialog).toHaveCount(0);
    await expect(page.getByRole('button', { name: 'Toggle Queue', exact: true })).toBeFocused();
    if (width < 768) await expect(page.getByRole('dialog', { name: 'Now playing' })).toBeVisible();
  });
}

test('prebuffers and promotes Up Next tracks, then refills without duplicating the queue', async ({ page }) => {
  await page.setViewportSize({ width: 1024, height: 768 });
  await installTauriFixture(page, {
    radioPages: [
      ['Radio A', 'Radio B', 'Radio C'],
      ['Radio B', 'Radio D', 'Radio E'],
    ],
  });
  await page.addInitScript(() => {
    const original = HTMLMediaElement.prototype.play;
    HTMLMediaElement.prototype.play = function (this: HTMLMediaElement) {
      Object.assign(window, { __radioAudio: this });
      return original.call(this);
    };
  });
  await page.goto('/collections');
  await page.getByRole('row', { name: 'Play YouTube Fixture', exact: true }).click();
  await expect(page.getByRole('row', { name: 'Pause YouTube Fixture', exact: true })).toBeVisible();
  await page.getByRole('button', { name: 'Toggle Queue' }).click();
  const drawer = page.getByRole('dialog', { name: 'Playing tracks' });
  const playing = drawer.getByRole('list', { name: 'Playing queue' });
  const upNext = drawer.getByRole('list', { name: 'Up Next' });
  const suggested = (name: string) =>
    upNext.getByRole('button', { name: `Play ${name} from Up Next`, exact: true });
  const active = (name: string) =>
    playing.getByRole('button', { name: `Play ${name}`, exact: true });
  const calls = () => page.evaluate(() => (window as unknown as {
    __calls: { command: string; args: Record<string, unknown> }[];
  }).__calls);
  await expect(playing.getByRole('listitem')).toHaveCount(1);
  await expect(upNext.getByRole('listitem')).toHaveCount(3);
  await page.evaluate(() => {
    const audio = (window as unknown as { __radioAudio: HTMLAudioElement }).__radioAudio;
    audio.currentTime = 15;
    audio.dispatchEvent(new Event('timeupdate'));
  });
  await expect.poll(calls).toContainEqual({
    command: 'prepare_stream',
    args: { preparationId: expect.any(String), youtubeId: 'radio000000' },
  });
  await page.evaluate(() => {
    const audio = (window as unknown as { __radioAudio: HTMLAudioElement }).__radioAudio;
    audio.dispatchEvent(new Event('ended'));
  });
  await expect(active('Radio A')).toHaveAttribute('data-current', 'true');
  await expect(suggested('Radio A')).toHaveCount(0);
  await expect(suggested('Radio D')).toBeVisible();
  await expect(suggested('Radio B')).toHaveCount(1);
  expect(await calls()).toContainEqual({
    command: 'online_radio',
    args: { youtubeId: 'fixture0001', continuation: '1', upcoming: true },
  });
  expect(await calls()).toContainEqual({
    command: 'consume_prepared_stream',
    args: { preparationId: expect.any(String) },
  });
  await suggested('Radio D').press('Enter');
  await expect(active('Radio D')).toHaveAttribute('data-current', 'true');
  await expect(playing.getByRole('listitem').last()).toContainText('Radio D');
  await expect(suggested('Radio D')).toHaveCount(0);
  await expect(suggested('Radio C')).toBeVisible();
  await drawer.getByRole('button', { name: 'Clear Queue' }).click();
  await expect(drawer.getByText('Start playback to load recommendations.')).toBeVisible();
});

test('the player Next button promotes the first Up Next track at the end of the queue', async ({ page }) => {
  await page.setViewportSize({ width: 1440, height: 800 });
  await installTauriFixture(page, { platform: 'windows', radioPages: [['Radio A', 'Radio B']] });
  await page.goto('/collections');
  await page.getByRole('row', { name: 'Play YouTube Fixture', exact: true }).dblclick();
  const panel = page.getByRole('complementary', { name: 'Queue' });
  const playing = panel.getByRole('list', { name: 'Playing queue' });
  const upNext = panel.getByRole('list', { name: 'Up Next' });
  await expect(playing.getByRole('listitem')).toHaveCount(1);
  await expect(upNext.getByRole('button', { name: 'Play Radio A from Up Next', exact: true })).toBeVisible();
  await page.getByRole('button', { name: 'Next', exact: true }).click();
  await expect(playing.getByRole('button', { name: 'Play Radio A', exact: true })).toHaveAttribute('data-current', 'true');
  await expect(playing.getByRole('listitem')).toHaveCount(2);
  await expect(upNext.getByRole('button', { name: 'Play Radio A from Up Next', exact: true })).toHaveCount(0);
  await expect(upNext.getByRole('button', { name: 'Play Radio B from Up Next', exact: true })).toBeVisible();
});

test('the player Previous button stays within Playing Tracks and leaves Up Next intact', async ({ page }) => {
  await page.setViewportSize({ width: 1440, height: 800 });
  await installTauriFixture(page, { platform: 'windows', radioPages: [['Radio A', 'Radio B']] });
  await page.goto('/collections');
  await page.getByRole('row', { name: 'Play YouTube Fixture', exact: true }).dblclick();
  const panel = page.getByRole('complementary', { name: 'Queue' });
  const playing = panel.getByRole('list', { name: 'Playing queue' });
  const upNext = panel.getByRole('list', { name: 'Up Next' });
  const original = playing.getByRole('button', { name: 'Play YouTube Fixture', exact: true });
  const promoted = playing.getByRole('button', { name: 'Play Radio A', exact: true });
  const next = page.getByRole('button', { name: 'Next', exact: true });
  const previous = page.getByRole('button', { name: 'Previous', exact: true });

  await expect(upNext.getByRole('listitem')).toHaveCount(2);
  await next.click();
  await expect(promoted).toHaveAttribute('data-current', 'true');
  await previous.click();
  await expect(original).toHaveAttribute('data-current', 'true');
  await next.click();
  await expect(promoted).toHaveAttribute('data-current', 'true');
  await original.click({ button: 'right' });
  await page.getByRole('menuitem', { name: /remove from queue/i }).click();
  await expect(playing.getByRole('listitem')).toHaveCount(1);
  await previous.click();
  await expect(promoted).toHaveAttribute('data-current', 'true');
  await expect(upNext.getByRole('listitem')).toContainText(['Radio B']);
});

test('offline Up Next keeps its order when the playing seed and a suggestion leave Collections', async ({ page }) => {
  await page.setViewportSize({ width: 1440, height: 800 });
  await installTauriFixture(page, { platform: 'windows', trackCount: 4, localRecommendations: true });
  await page.goto('/collections');
  await page.getByRole('row', { name: 'Play Song 00000', exact: true }).dblclick();
  const panel = page.getByRole('complementary', { name: 'Queue' });
  await panel.getByRole('button', { name: 'Offline', exact: true }).click();
  const upNext = panel.getByRole('list', { name: 'Up Next' });
  const playing = panel.getByRole('list', { name: 'Playing queue' });
  const recommendations = upNext.getByRole('listitem');
  await expect(recommendations).toContainText(['Song 00001', 'Song 00002', 'Song 00003']);

  async function removeFromCollections(track: ReturnType<typeof page.getByRole>) {
    await track.click({ button: 'right' });
    await page.getByRole('menuitem', { name: 'Remove from collections', exact: true }).click();
    const confirmation = page.getByRole('alertdialog');
    await expect(confirmation).toContainText('recommendation');
    await confirmation.getByRole('button', { name: 'Remove from Collections', exact: true }).click();
    await expect(confirmation).toHaveCount(0);
  }

  await removeFromCollections(playing.getByRole('button', { name: 'Play Song 00000', exact: true }));
  await expect(page.getByRole('row', { name: /Song 00000/ })).toHaveCount(0);
  await expect(recommendations).toContainText(['Song 00001', 'Song 00002', 'Song 00003']);
  await expect(playing.getByRole('button', { name: 'Play Song 00000', exact: true })).toHaveAttribute('data-current', 'true');

  await removeFromCollections(page.getByRole('row', { name: 'Play Song 00002', exact: true }));
  await expect(recommendations).toHaveCount(2);
  await expect(recommendations).toContainText(['Song 00001', 'Song 00003']);
  expect(await page.evaluate(() => (window as unknown as {
    __calls: { command: string }[];
  }).__calls.filter((call) => call.command === 'recommendation_local'))).toHaveLength(1);
});

test('a connection change keeps the published offline Up Next list', async ({ page }) => {
  await page.setViewportSize({ width: 1440, height: 800 });
  await installTauriFixture(page, { platform: 'windows', trackCount: 4, localRecommendations: true });
  await page.goto('/collections');
  await page.getByRole('row', { name: 'Play Song 00000', exact: true }).dblclick();
  const panel = page.getByRole('complementary', { name: 'Queue' });
  await panel.getByRole('button', { name: 'Offline', exact: true }).click();
  const recommendations = panel.getByRole('list', { name: 'Up Next' }).getByRole('listitem');
  const titles = ['Song 00001', 'Song 00002', 'Song 00003'];
  await expect(recommendations).toContainText(titles);

  for (const online of [false, true]) {
    await page.evaluate((online) => {
      Object.defineProperty(navigator, 'onLine', { configurable: true, get: () => online });
      window.dispatchEvent(new Event(online ? 'online' : 'offline'));
    }, online);
    await expect(recommendations).toContainText(titles);
    expect(await page.evaluate(() => (window as unknown as {
      __calls: { command: string }[];
    }).__calls.filter((call) => call.command === 'recommendation_local'))).toHaveLength(1);
  }
});

test('queue search retains original indices for removal and playback in a large queue', async ({
  page,
}) => {
  await page.setViewportSize({ width: 1024, height: 800 });
  await installTauriFixture(page);
  await page.addInitScript(() => {
    const tracks = Array.from({ length: 5000 }, (_, i) => ({
      id: `youtube:${String(i + 20000).padStart(11, '0')}`,
      youtubeId: String(i + 20000).padStart(11, '0'),
      title: `Queue song ${String(i).padStart(4, '0')}`,
      artist: i >= 4998 ? 'Needle singer' : 'Other',
      duration: 30,
      source: 'youtube',
    }));
    localStorage.setItem(
      'resonance.v1.playlists',
      JSON.stringify([{ id: 'search-queue', name: 'Search queue', tracks }]),
    );
  });
  await page.goto('/playlists/search-queue');
  await expect(page.getByRole('row', { name: 'Play Queue song 0000', exact: true })).toBeVisible();
  await page.getByRole('button', { name: 'Play all', exact: true }).click();
  await page.getByRole('button', { name: 'Toggle Queue' }).click();
  const dialog = page.getByRole('dialog', { name: 'Playing tracks' });
  const search = dialog.getByRole('searchbox', { name: 'Search queue' });
  await search.fill('no results');
  await expect(dialog.getByText('No matching tracks.')).toBeVisible();
  await search.fill('Needle');
  await expect(dialog.getByRole('status')).toHaveText('2 of 5000 tracks');
  const list = dialog.getByRole('list', { name: 'Playing queue' });
  await expect(list.getByRole('listitem')).toHaveCount(2);
  await dialog
    .getByRole('button', { name: 'Actions for Queue song 4998', exact: true })
    .click();
  await page.getByRole('menuitem', { name: 'Remove from Queue', exact: true }).click();
  await expect(dialog.getByRole('status')).toHaveText('1 of 4999 tracks');
  const last = list.getByRole('button', { name: 'Play Queue song 4999', exact: true });
  await last.click();
  await expect(last).toHaveAttribute('data-current', 'true');
  await search.fill('');
  await expect(list.getByRole('listitem').first()).toHaveAttribute('aria-setsize', '4999');
  expect(await list.getByRole('listitem').count()).toBeLessThan(30);
  await dialog.getByRole('button', { name: 'Clear Queue' }).click();
  await expect(dialog.getByText(/The queue is empty/)).toBeVisible();
  await expect(dialog.getByRole('button', { name: 'Clear Queue' })).toBeDisabled();
});

test('removing the playing entry clears the player when its successor fails', async ({ page }) => {
  await page.setViewportSize({ width: 1920, height: 850 });
  const successor = '00000000001';
  await installTauriFixture(page, { platform: 'windows', trackCount: 3,
    playbackDurations: { [successor]: 45 } });
  await page.route(`**/fixture-${successor}.wav`, (route) => route.abort());
  await page.goto('/');
  const saved = page.getByRole('region', { name: 'Recently Added' });
  await saved.getByRole('button', { name: 'Play Song 00000', exact: true }).click();
  const player = page.getByRole('contentinfo', { name: 'Music player' });
  await expect(player.getByRole('button', { name: 'Pause', exact: true })).toBeVisible();
  await saved.getByRole('button', { name: 'Actions for Song 00001', exact: true }).click();
  await page.getByRole('menuitem', { name: 'Queue Last', exact: true }).click();
  const list = page.getByRole('list', { name: 'Playing queue' });
  await list.getByRole('button', { name: 'Play Song 00000', exact: true }).click({ button: 'right' });
  await page.getByRole('menuitem', { name: 'Remove from Queue', exact: true }).click();
  await expect(page.getByText(/Skipped Song 00001:/)).toBeVisible();
  await expect(page.getByRole('button', { name: 'Retry', exact: true })).toHaveCount(0);
  await expect(player.getByRole('heading', { name: 'No Track Selected' })).toBeVisible();
  await expect(player.getByRole('slider', { name: 'Track progress' })).toHaveValue('0');
  await expect(list.locator('[data-current=true]')).toHaveCount(0);
  await expect(list.getByRole('listitem')).toHaveCount(1);
  await expect(list.getByRole('button', { name: 'Play Song 00001', exact: true })).toBeVisible();
});

test('desktop dock keeps one scrollbar, jumps between sections and uses desktop selection and menus', async ({ page }) => {
  await page.setViewportSize({ width: 1920, height: 800 });
  await installTauriFixture(page, { platform: 'windows', radioPages: [['Radio suggestion']] });
  await page.addInitScript(() => {
    const tracks = Array.from({ length: 100 }, (_, i) => ({
      id: `youtube:${String(i + 20000).padStart(11, '0')}`,
      youtubeId: String(i + 20000).padStart(11, '0'),
      title: `Queue song ${i}`, duration: 30, source: 'youtube',
    }));
    localStorage.setItem('resonance.v1.playlists', JSON.stringify([{ id: 'dock', name: 'Dock', tracks }]));
  });
  await page.goto('/playlists/dock');
  await page.getByRole('button', { name: 'Play all', exact: true }).click();
  const dock = page.getByRole('complementary', { name: 'Queue', exact: true });
  await expect(dock).toBeInViewport();
  await expect(page.getByRole('dialog', { name: 'Playing tracks' })).toHaveCount(0);
  await expect(page.getByRole('button', { name: 'Toggle Queue' })).toHaveCount(0);
  const search = dock.getByRole('searchbox', { name: 'Search queue' });
  const first = dock.getByRole('button', { name: 'Play Queue song 0', exact: true });
  const second = dock.getByRole('button', { name: 'Play Queue song 1', exact: true });
  await expect(first).toHaveAttribute('aria-current', 'true');
  await second.click();
  await expect(second).toHaveAttribute('aria-pressed', 'true');
  await expect(first).toHaveAttribute('aria-current', 'true');
  await second.dblclick();
  await expect(second).toHaveAttribute('aria-current', 'true');
  await second.press('Shift+ArrowDown');
  const third = dock.getByRole('button', { name: 'Play Queue song 2', exact: true });
  await expect(third).toBeFocused();
  await expect(third).toHaveCSS('outline-style', 'none');
  await expect(second).toHaveAttribute('aria-pressed', 'true');
  await expect(third).toHaveAttribute('aria-pressed', 'true');
  const color = await second.locator('..').evaluate((node) => getComputedStyle(node).backgroundColor);
  await expect(third.locator('..')).toHaveCSS('background-color', color);
  await third.press('Shift+ArrowUp');
  await expect(third).toHaveAttribute('aria-pressed', 'false');
  await expect(second).toHaveAttribute('aria-pressed', 'true');
  await second.press('Control+a');
  await second.click({ button: 'right' });
  const menu = page.getByRole('menu');
  await expect(menu.getByRole('menuitem', { name: 'Remove selected from Queue' })).toBeVisible();
  await expect(menu.getByRole('menuitem', { name: 'Queue selected next' })).toHaveCount(0);
  await page.keyboard.press('Escape');
  await expect(dock.getByRole('button', { name: 'Actions for Queue song 1' })).toHaveCount(0);
  const scroll = dock.locator('[data-queue-scroll]');
  const upNext = dock.getByTitle('Jump to Up Next');
  await expect(upNext).toBeInViewport();
  await upNext.click();
  const suggestion = dock.getByRole('button', { name: 'Play Radio suggestion from Up Next' });
  await expect(suggestion).toBeInViewport();
  await expect(search).toBeInViewport();
  expect(await scroll.evaluate((node) => node.scrollTop)).toBeGreaterThan(1000);
  await suggestion.click({ button: 'right' });
  await expect(menu.getByRole('menuitem', { name: 'Queue Next', exact: true })).toBeVisible();
  await expect(menu.getByRole('menuitem', { name: 'Remove from Queue', exact: true })).toHaveCount(0);
  await page.keyboard.press('Escape');
  await dock.getByTitle('Jump to Playing Tracks').click();
  await expect(first).toBeInViewport();
  expect(await scroll.evaluate((node) => node.scrollTop)).toBe(0);
  expect(await dock.locator('[role=list]').evaluateAll((nodes) =>
    nodes.every((node) => getComputedStyle(node).overflowY === 'visible'))).toBe(true);
  await page.setViewportSize({ width: 1024, height: 800 });
  await expect(dock).toHaveCount(0);
  await page.getByRole('button', { name: 'Toggle Queue' }).click();
  await expect(page.getByRole('dialog', { name: 'Playing tracks' })).toBeVisible();
});

test('mobile queue drag indicator dismisses its bottom sheet', async ({ page }) => {
  await page.setViewportSize({ width: 375, height: 800 });
  await installTauriFixture(page);
  await page.goto('/collections');
  await page.getByRole('row', { name: 'Play YouTube Fixture', exact: true }).click();
  await page.getByRole('button', { name: 'Open full player' }).click();
  await page.getByRole('button', { name: 'Toggle Queue' }).click();
  const dialog = page.getByRole('dialog', { name: 'Playing tracks' });
  const indicator = dialog.getByRole('button', { name: 'Close playing tracks' });
  await swipe(page, indicator, 60, 10);
  await expect(dialog).toBeVisible();
  await swipe(page, indicator, 0, 120, true);
  await expect(dialog).toBeVisible();
  await swipe(page, indicator, 0, 120);
  await expect(dialog).toHaveCount(0);
  const player = page.getByRole('dialog', { name: 'Now playing' });
  await expect(player).toBeVisible();
  await expect(player.getByRole('button', { name: 'Toggle Queue' })).toBeFocused();
  await expect(player.getByRole('heading', { name: 'YouTube Fixture' })).toBeVisible();
});
