import { expect, test } from '@playwright/test';
import { installTauriFixture } from './tauri';

test('Home offers Explore for a new profile', async ({ page }) => {
  await installTauriFixture(page, { trackCount: 0 });
  await page.goto('/');
  await page.getByRole('link', { name: 'Explore music' }).click();
  await expect(page).toHaveURL(/\/explore$/);
});

test('Home suggests saved tracks without changing playback until a track is chosen', async ({ page }) => {
  await installTauriFixture(page, { trackCount: 3 });
  await page.goto('/');
  const saved = page.getByRole('region', { name: 'Recently Added' });
  await expect(saved.getByRole('listitem')).toHaveCount(3);
  await expect(page.getByRole('button', { name: /Resume playback/ })).toHaveCount(0);
  await saved.getByRole('button', { name: 'Play Song 00000' }).click();
  await expect(page.getByText('Now playing', { exact: true })).toBeVisible();
  await expect(saved.getByRole('button', { name: 'Play Song 00000' })).toHaveCount(0);
});
