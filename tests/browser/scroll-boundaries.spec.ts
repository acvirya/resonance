import { expect, test } from '@playwright/test';
import { installTauriFixture } from './tauri';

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
      if (['/collections', '/favorites', '/playlists/bulk'].includes(route)) {
        for (let i = 0; i < 7; i++) {
          const next = page.getByRole('button', { name: 'Next page', exact: true });
          await expect(next).toBeEnabled();
          await next.click();
          await expect(page.getByRole('row').first()).toHaveAttribute(
            'aria-label',
            `Play Song ${String((i + 1) * 200).padStart(5, '0')}`,
          );
        }
      }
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
