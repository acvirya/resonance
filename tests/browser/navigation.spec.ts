import { expect, test } from '@playwright/test';
import { installTauriFixture } from './tauri';

for (const width of [320, 375, 768, 1024, 1920]) {
  test(`Home and Library categories remain reachable with persistent navigation at ${width}px`, async ({
    page,
  }, testInfo) => {
    await page.setViewportSize({ width, height: 480 });
    await installTauriFixture(page);
    await page.goto('/');
    await expect(page.getByRole('heading', { name: 'Home', exact: true })).toBeVisible();
    await expect(page.getByRole('region', { name: 'Recommendations' })).toBeVisible();
    await expect(page.getByRole('button', { name: 'Open navigation' })).toHaveCount(0);
    const nav = page.getByRole('navigation', {
      name: width < 768 ? 'Bottom navigation' : 'Main navigation',
      exact: true,
    });
    await expect(nav.getByRole('link')).toHaveCount(4);
    for (const name of ['Home', 'Explore', 'Library', 'Settings'])
      await expect(nav.getByRole('link', { name, exact: true })).toBeInViewport();
    for (const [name, path] of [
      ['Recents', '/recent'],
      ['Collections', '/collections'],
      ['Favorites', '/favorites'],
      ['Playlists', '/playlists'],
      ['Downloads', '/downloads'],
    ]) {
      await nav.getByRole('link', { name: 'Library', exact: true }).click();
      const categories = page.getByRole('navigation', { name: 'Library categories' });
      await expect(categories.getByRole('link')).toHaveCount(5);
      await categories.getByRole('link', { name, exact: true }).click();
      await expect(page).toHaveURL(new RegExp(`${path}$`));
      await expect(page.getByRole('heading', { name, exact: true })).toBeVisible();
      await expect(nav.getByRole('link', { name: 'Library', exact: true })).toHaveAttribute(
        'aria-current',
        'page',
      );
    }
    await nav.getByRole('link', { name: 'Library', exact: true }).click();
    await page.getByRole('link', { name: 'Collections', exact: true }).click();
    await page.getByRole('row', { name: 'Play YouTube Fixture', exact: true }).click();
    await nav.getByRole('link', { name: 'Home', exact: true }).click();
    await expect(
      page.locator('footer').getByRole('button', { name: 'Pause', exact: true }),
    ).toBeVisible();
    if (width < 768) {
      const bounds = (await nav.boundingBox())!,
        player = (await page.locator('footer').boundingBox())!;
      expect(player.y + player.height).toBeLessThanOrEqual(bounds.y);
      expect(bounds.y + bounds.height).toBe(480);
      await page.getByRole('button', { name: 'Open full player' }).click();
      await expect(nav).toHaveCount(0);
      await page.keyboard.press('Escape');
      await expect(nav.getByRole('link', { name: 'Home', exact: true })).toHaveAttribute(
        'aria-current',
        'page',
      );
    }
    await testInfo.attach(`home-navigation-${width}`, {
      body: await page.screenshot(),
      contentType: 'image/png',
    });
  });
}
