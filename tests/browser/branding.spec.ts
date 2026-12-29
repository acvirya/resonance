import { expect, test } from '@playwright/test';
import { installTauriFixture } from './tauri';

test('the title bar displays the favicon and the sidebar starts with navigation', async ({ page }) => {
  await page.setViewportSize({ width: 1024, height: 720 });
  await installTauriFixture(page);
  await page.goto('/');
  const favicon = await page
    .locator('link[rel="icon"]')
    .evaluate((link: HTMLLinkElement) => link.href);
  const logo = page.getByRole('button', { name: 'Resonance menu' }).locator('img');
  await expect(logo).toBeVisible();
  await expect(logo).toHaveJSProperty('currentSrc', favicon);
  await expect(logo).toHaveJSProperty('naturalWidth', 128);
  await expect(logo).toHaveAttribute('alt', '');
  const sidebar = page.getByRole('complementary', { name: 'Navigation' });
  await expect(sidebar.getByRole('navigation', { name: 'Main navigation' })).toBeVisible();
  await expect(sidebar.locator('img')).toHaveCount(0);
});
