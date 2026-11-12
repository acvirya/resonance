import { test, expect } from '@playwright/test';
import { installTauriFixture } from './tauri';

test('size budget persists and deleting a download retains Collections and favorite', async ({
  page,
}) => {
  await installTauriFixture(page, { cacheTracks: 3 });
  await page.setViewportSize({ width: 375, height: 800 });
  await page.goto('/explore');
  await page.getByLabel('Search online').fill('fixture');
  await page.getByRole('button', { name: 'Search', exact: true }).click();
  await page.getByRole('button', { name: 'Add Online Fixture to favorites' }).click();
  const actions = page.getByRole('button', { name: 'Actions for Online Fixture' });
  await actions.click();
  await page.getByRole('menuitem', { name: 'Download Online Fixture', exact: true }).click();
  await expect(page.getByRole('img', { name: 'Available offline' })).toBeVisible();
  await page.goto('/settings');
  const size = page.getByLabel('Cache size limit in GB');
  await size.fill('1.5');
  await size.press('Tab');
  await page.reload();
  await expect(size).toHaveValue('1.5');
  await expect(page.getByLabel('Storage usage')).toContainText('Download offline');
  await expect(page.getByLabel('Storage usage')).toContainText('1 lagu');
  await page.goto('/favorites');
  await actions.click();
  await page.getByRole('menuitem', { name: 'Delete download', exact: true }).click();
  await expect(page.getByRole('img', { name: 'Available offline' })).toHaveCount(0);
  await expect(page.getByRole('img', { name: 'In Collections' })).toBeVisible();
  await expect(
    page.getByRole('button', { name: 'Remove Online Fixture from favorites' }),
  ).toBeVisible();
});
