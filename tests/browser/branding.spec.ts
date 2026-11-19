import { expect, test } from '@playwright/test';
import { installTauriFixture } from './tauri';

test('the title bar and sidebar display the same app icon as the favicon', async ({ page }) => {
  await page.setViewportSize({ width: 1024, height: 720 });
  await installTauriFixture(page);
  await page.goto('/');
  const favicon = await page
    .locator('link[rel="icon"]')
    .evaluate((link: HTMLLinkElement) => link.href);
  for (const logo of [
    page.getByRole('button', { name: 'Resonance menu' }).locator('img'),
    page.getByRole('complementary', { name: 'Navigation' }).locator('img'),
  ]) {
    await expect(logo).toBeVisible();
    await expect(logo).toHaveJSProperty('currentSrc', favicon);
    await expect(logo).toHaveJSProperty('naturalWidth', 128);
    await expect(logo).toHaveAttribute('alt', '');
  }
});
