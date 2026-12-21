import { expect, test } from '@playwright/test';
import { installTauriFixture } from './tauri';

for (const path of ['/collections', '/favorites', '/recent', '/playlists/scroll', '/explore']) {
  test(`track updates preserve page scroll in ${path}`, async ({ page }) => {
    await installTauriFixture(page, { trackCount: 150, remoteCount: 150 });
    await page.goto('/collections');
    await page.evaluate(() => {
      const tracks = Array.from({ length: 150 }, (_, i) => ({
        id: `youtube:${String(i).padStart(11, '0')}`,
        youtubeId: String(i).padStart(11, '0'),
        title: `Song ${String(i).padStart(5, '0')}`,
        artist: 'Test Artist',
        duration: 30,
        source: 'youtube',
        inLibrary: true,
        isFavorite: true,
        recent: 200 - i,
      }));
      localStorage.setItem(
        '__native_fixture',
        JSON.stringify({
          records: Object.fromEntries(tracks.map((t) => [t.id, t])),
          playlists: [{ id: 'scroll', name: 'Scroll playlist', tracks }],
          migrated: true,
        }),
      );
    });
    await page.goto(path === '/explore' ? '/collections' : path);
    if (path === '/explore') {
      await expect(page.getByRole('row', { name: 'Play Song 00000', exact: true })).toBeVisible();
      await page.getByRole('link', { name: 'Explore', exact: true }).click();
      await page.getByLabel('Search online').fill('music');
      await page.getByRole('button', { name: 'Search', exact: true }).click();
    }
    const list = page.getByRole('list', { name: 'Track list', exact: true });
    await expect(list).toBeVisible();
    const main = page.locator('main');
    await main.evaluate((el) => (el.scrollTop = 3000));
    const row = list.getByRole('row', { name: 'Play Song 00050', exact: true });
    await row.scrollIntoViewIfNeeded();
    await row.click({ button: 'right' });
    const before = await main.evaluate((el) => el.scrollTop);
    expect(before).toBeGreaterThan(1000);
    await page.getByRole('menuitem', { name: 'Track details' }).click();
    await page.getByRole('button', { name: 'Edit metadata', exact: true }).click();
    const dialog = page.getByRole('dialog', { name: 'Edit Metadata', exact: true });
    await dialog.getByLabel('Artist', { exact: true }).fill('Edited artist');
    await dialog.getByRole('button', { name: 'Save metadata', exact: true }).click();
    await expect(dialog).toHaveCount(0);
    const item = list
      .getByRole('listitem')
      .filter({ has: page.getByRole('row', { name: 'Play Song 00050', exact: true }) });
    await expect(item).toContainText('Edited artist');
    // Wait for the debounced catalogue refresh as well as the immediate store update.
    await expect
      .poll(() => page.getByText('Loading collections…', { exact: true }).count())
      .toBe(0);
    await page.waitForTimeout(350);
    expect(Math.abs((await main.evaluate((el) => el.scrollTop)) - before)).toBeLessThan(65);
    await expect(row).toBeInViewport();
    await item.getByRole('button', { name: /from favorites/ }).click();
    await page.waitForTimeout(350);
    expect(Math.abs((await main.evaluate((el) => el.scrollTop)) - before)).toBeLessThan(65);
    if (path === '/collections') {
      await page.getByLabel('Search tracks').fill('Song 00001');
      await expect(list.getByRole('row', { name: 'Play Song 00001', exact: true })).toBeVisible();
      await expect.poll(() => main.evaluate((el) => el.scrollTop)).toBe(0);
    }
  });
}
