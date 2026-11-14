import { test, expect } from '@playwright/test';
import { installTauriFixture } from './tauri';

test('cold server serves the first page without dependency-triggered document reloads', async ({
  page,
}) => {
  await installTauriFixture(page, { trackCount: 1 });
  await page.addInitScript(() => {
    const key = 'resonance-test-document-loads';
    sessionStorage.setItem(key, String(Number(sessionStorage.getItem(key) ?? 0) + 1));
  });
  await page.goto('/');
  await expect(page.getByRole('heading', { name: 'Home', exact: true })).toBeVisible();
  await page.getByRole('link', { name: 'Explore', exact: true }).first().click();
  await expect(page.getByRole('heading', { name: 'Explore', exact: true })).toBeVisible();
  await page.getByRole('link', { name: 'Settings', exact: true }).first().click();
  await expect(page.getByRole('heading', { name: 'Settings', exact: true })).toBeVisible();
  expect(await page.evaluate(() => sessionStorage.getItem('resonance-test-document-loads'))).toBe(
    '1',
  );
});
