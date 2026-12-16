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

test('opening a mix preserves playback and the three actions use the normal queue order', async ({ page }) => {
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
  const order = () => queue.getByRole('button', { name: /^Play Song/ }).evaluateAll((rows) => rows.map((row) => row.getAttribute('aria-label')));
  await mix.click();
  await dialog.getByRole('button', { name: 'Queue Next', exact: true }).click();
  await expect.poll(order).toEqual(['Play Song 00001', 'Play Song 00001', 'Play Song 00002', 'Play Song 00003', 'Play Song 00002', 'Play Song 00003']);
  await mix.click();
  await dialog.getByRole('button', { name: 'Queue Last', exact: true }).click();
  await expect.poll(order).toEqual(['Play Song 00001', 'Play Song 00001', 'Play Song 00002', 'Play Song 00003', 'Play Song 00002', 'Play Song 00003', 'Play Song 00001', 'Play Song 00002', 'Play Song 00003']);
  await page.getByRole('link', { name: 'Settings' }).click();
  await page.getByRole('button', { name: 'Recommendation System' }).click();
  await page.getByRole('switch', { name: 'Enable Offline Recommendations' }).click();
  await expect(page.getByRole('switch', { name: 'Enable Offline Recommendations' })).not.toBeChecked();
  await page.getByRole('link', { name: 'Home', exact: true }).click();
  await expect(mix).toHaveCount(0);
  await expect(queue.getByRole('listitem')).toHaveCount(9);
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
