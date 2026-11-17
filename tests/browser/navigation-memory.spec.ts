import { expect, test } from '@playwright/test';
import { installTauriFixture } from './tauri';

test('restores collection pagination, query and virtual scroll after navigation and Back', async ({
  page,
}) => {
  await installTauriFixture(page, { trackCount: 1500 });
  await page.goto('/collections');
  await page.getByRole('searchbox', { name: 'Search tracks', exact: true }).fill('Song');
  await expect(page.getByRole('row', { name: 'Play Song 00000', exact: true })).toBeVisible();
  await page.getByRole('button', { name: 'Next page', exact: true }).click();
  await expect(page.getByRole('row', { name: 'Play Song 00200', exact: true })).toBeVisible();
  await page.locator('main').evaluate((main) => {
    main.scrollTop = 2400;
  });
  await expect.poll(() => page.locator('main').evaluate((m) => m.scrollTop)).toBe(2400);
  await page
    .getByRole('navigation', { name: 'Main navigation', exact: true })
    .getByRole('link', { name: 'Home', exact: true })
    .click();
  await expect(page).toHaveURL(/\/$/);
  await expect(page.getByRole('heading', { name: 'Home', exact: true })).toBeVisible();
  await page.goBack();
  await expect(page).toHaveURL(/\/collections$/);
  await expect(page.getByRole('searchbox', { name: 'Search tracks', exact: true })).toHaveValue(
    'Song',
  );
  await expect.poll(() => page.locator('main').evaluate((m) => m.scrollTop)).toBe(2400);
  await expect(page.getByRole('navigation', { name: 'Collection pages' })).toContainText('201');
  await page.reload();
  await expect(page.getByRole('searchbox', { name: 'Search tracks', exact: true })).toHaveValue(
    'Song',
  );
  await expect.poll(() => page.locator('main').evaluate((m) => m.scrollTop)).toBe(2400);
});

