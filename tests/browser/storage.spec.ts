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
  await page.goto('/settings/storage');
  await page.locator('#cache summary').click();
  const size = page.getByLabel('Cache size limit in GB');
  await size.fill('1.5');
  await size.press('Tab');
  await page.reload();
  await page.locator('#cache summary').click();
  await expect(size).toHaveValue('1.5');
  await expect(page.getByLabel('Storage usage')).toContainText('Offline downloads');
  await expect(page.getByLabel('Storage usage')).toContainText('1 track');
  await page.goto('/favorites');
  await actions.click();
  await page.getByRole('menuitem', { name: 'Delete download', exact: true }).click();
  await expect(page.getByRole('img', { name: 'Available offline' })).toHaveCount(0);
  await expect(page.getByRole('img', { name: 'In Collections' })).toBeVisible();
  await expect(
    page.getByRole('button', { name: 'Remove Online Fixture from favorites' }),
  ).toBeVisible();
});

test('storage accounts for Undo, staging and disk headroom without overflowing mobile', async ({
  page,
}) => {
  await page.setViewportSize({ width: 320, height: 800 });
  await installTauriFixture(page, { lowDisk: true });
  await page.goto('/settings/storage');
  const usage = page.getByLabel('Storage usage');
  await expect(usage).toContainText('Undo storage');
  await expect(usage).toContainText('Download staging');
  await expect(usage).toContainText('1.00 MB');
  await expect(usage).toContainText('2.00 KB');
  await expect(usage).toContainText('Available disk space');
  await expect(usage.getByRole('alert')).toContainText('Disk space is low');
  await usage.getByRole('button', { name: 'Refresh usage' }).click();
  expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(320);
});
