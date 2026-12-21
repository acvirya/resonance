import { expect, test } from '@playwright/test';
import { installTauriFixture } from './tauri';

test('keeps the window chrome in place when wheel scrolling reaches a boundary', async ({
  page,
}) => {
  await page.setViewportSize({ width: 1200, height: 800 });
  await installTauriFixture(page, { trackCount: 100 });
  await page.goto('/collections');
  await expect(page.getByRole('row').first()).toBeVisible();

  const main = page.getByRole('main');
  const sidebar = page.getByLabel('Navigation', { exact: true });
  const titleBar = page.getByLabel('Title bar');
  const player = page.locator('footer');
  const chrome = { title: await titleBar.boundingBox(), player: await player.boundingBox() };
  const scrollTop = () => main.evaluate((host) => host.scrollTop);
  const paint = () =>
    page.evaluate(
      () =>
        new Promise<void>((resolve) => {
          requestAnimationFrame(() => requestAnimationFrame(() => resolve()));
        }),
    );

  await main.hover();
  await page.mouse.wheel(0, -1000);
  await paint();
  expect(await scrollTop()).toBe(0);

  await page.mouse.wheel(0, 500);
  await expect.poll(scrollTop).toBeGreaterThan(0);
  const bottom = await main.evaluate((host) => {
    host.scrollTop = host.scrollHeight;
    return host.scrollTop;
  });
  await page.mouse.wheel(0, 1000);
  await paint();
  expect(await scrollTop()).toBe(bottom);

  await sidebar.hover();
  await page.mouse.wheel(0, -1000);
  await paint();
  expect(await scrollTop()).toBe(bottom);
  expect(await page.evaluate(() => window.scrollY)).toBe(0);
  expect(await titleBar.boundingBox()).toEqual(chrome.title);
  expect(await player.boundingBox()).toEqual(chrome.player);

  // Headless Chromium does not paint the Windows WebView2 rubber-band effect.
  for (const scroller of [page.locator('html'), page.locator('body'), main, sidebar]) {
    await expect(scroller).toHaveCSS('overscroll-behavior', 'none');
  }
  await expect(page.locator('html')).toHaveCSS('overflow', 'hidden');
});

test('remeasures visible tracks when content above the list changes height', async ({ page }) => {
  await installTauriFixture(page, { trackCount: 1500 });
  await page.goto('/collections');
  const list = page.getByRole('list', { name: 'Track list', exact: true });
  const main = page.locator('main');
  await expect(list.getByRole('row').first()).toBeVisible();
  await main.evaluate((host) => {
    host.style.overflowAnchor = 'none';
    host.scrollTop = 15000;
  });
  await expect(list.getByRole('row', { name: 'Play Song 00235', exact: true })).toBeInViewport();
  const index = await list.evaluate((node) => {
    node.parentElement!.style.paddingTop = '1600px';
    const host = node.closest('main')!.getBoundingClientRect();
    return Math.floor((host.bottom - 64 - node.getBoundingClientRect().top) / 64);
  });
  await expect(list.locator(`[data-virtual-index="${index}"]`)).toBeInViewport({ timeout: 3000 });
  expect(await main.evaluate((host) => host.scrollTop)).toBe(15000);
});

for (const width of [320, 375, 768, 1024, 1920]) {
  test(`last of 1425 tracks stays above the player at ${width}px`, async ({ page }) => {
    await page.setViewportSize({ width, height: width < 768 ? 667 : 900 });
    await installTauriFixture(page, { trackCount: 1425, remoteCount: 1425 });
    await page.addInitScript(() => {
      const tracks = Array.from({ length: 1425 }, (_, i) => ({
        id: `youtube:${String(i).padStart(11, '0')}`,
        youtubeId: String(i).padStart(11, '0'),
        title: `Song ${String(i).padStart(5, '0')}`,
        source: 'youtube',
        filePath: `/music/${i}.wav`,
        duration: 30,
      }));
      localStorage.setItem('resonance.v1.favorites', JSON.stringify(tracks.map((t) => t.id)));
      localStorage.setItem('resonance.v1.recent', JSON.stringify(tracks));
      localStorage.setItem(
        'resonance.v1.playlists',
        JSON.stringify([{ id: 'bulk', name: 'Bulk playlist', tracks }]),
      );
    });
    for (const route of ['/collections', '/favorites', '/recent', '/playlists/bulk', '/explore']) {
      await page.goto(route);
      if (route === '/explore') {
        await page.getByLabel('Search online').fill('fixture');
        await page.getByRole('button', { name: 'Search', exact: true }).click();
      }
      await expect(page.getByRole('row').first()).toBeVisible();
      const main = page.locator('main');
      await main.evaluate((element) => {
        element.scrollTop = element.scrollHeight;
      });
      const last = page.getByRole('row', {
        name: route === '/recent' ? 'Play Song 00099' : 'Play Song 01424',
        exact: true,
      });
      await expect(last).toBeInViewport({ ratio: 1 });
      const row = await last.boundingBox();
      const player = await page.locator('footer').boundingBox();
      expect(row!.y + row!.height).toBeLessThanOrEqual(player!.y);
      const list = page.getByRole('list', { name: 'Track list', exact: true });
      expect(await list.evaluate((element) => getComputedStyle(element).overflowY)).toBe('visible');
      expect(await main.evaluate((element) => getComputedStyle(element).backgroundImage)).toBe(
        'none',
      );
    }
  });
}
