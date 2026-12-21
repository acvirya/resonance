import { expect, test } from '@playwright/test';
import { installTauriFixture } from './tauri';

test('shows catalogue preview progress after Google sign-in', async ({ page }) => {
  await installTauriFixture(page, { platform: 'windows', holdSyncPreview: true });
  await page.goto('/settings');
  await page.getByRole('link', { name: 'Storage & Sync', exact: true }).click();
  await page.getByRole('button', { name: 'Connect Google Drive' }).click();
  const progress = page.getByRole('region', { name: 'Google Drive sync' }).getByRole('status');
  await expect(progress).toHaveText('Waiting for Google sign-in…');
  await page.evaluate(() => {
    const fixture = window as unknown as { reportSyncPreview: (event: { phase: string }) => void };
    fixture.reportSyncPreview({ phase: 'checkingAccount' });
  });
  await expect(progress).toHaveText('Checking your Google Drive account…');
  await page.evaluate(() => {
    const fixture = window as unknown as { reportSyncPreview: (event: { phase: string; files: number }) => void };
    fixture.reportSyncPreview({ phase: 'reading', files: 25 });
  });
  await expect(progress).toHaveText('Reading the Drive catalogue… 25 files checked.');
  await page.evaluate(() => {
    const fixture = window as unknown as { reportSyncPreview: (event: { phase: string }) => void };
    fixture.reportSyncPreview({ phase: 'applying' });
  });
  await expect(progress).toHaveText('Preparing the catalogue merge preview…');
  await page.evaluate(() => {
    (window as unknown as { finishSyncPreview: () => void }).finishSyncPreview();
  });
  await expect(page.getByRole('dialog', { name: 'Review catalogue merge' })).toBeVisible();
  await expect(progress).toBeHidden();
});

test('previews both catalogues before enabling Google Drive sync and resolves metadata conflicts', async ({ page }) => {
  await installTauriFixture(page, { platform: 'windows' });
  await page.goto('/settings');
  await page.getByRole('link', { name: 'Storage & Sync', exact: true }).click();
  const connect = page.getByRole('button', { name: 'Connect Google Drive', exact: true });
  await connect.click();
  const preview = page.getByRole('dialog', { name: 'Review catalogue merge' });
  const collections = preview.getByRole('row', { name: 'Collections 1 2' });
  await expect(collections).toBeVisible();
  await preview.getByRole('button', { name: 'Cancel' }).click();
  await expect(connect).toBeEnabled();
  await expect(page.getByText('Last sync', { exact: true })).toBeHidden();

  await connect.click();
  await preview.getByRole('button', { name: 'Merge and enable sync' }).click();
  await expect(page.getByText('Same catalogue', { exact: true })).toBeVisible();
  await expect(page.getByRole('heading', { name: 'Song 00000' })).toBeVisible();
  await page.getByRole('button', { name: 'Keep Album B' }).click();
  await expect(page.getByText('No unresolved metadata conflicts.')).toBeVisible();
});

test('allows reconnect retry after a background sync observes a busy preview', async ({ page }) => {
  await installTauriFixture(page, { platform: 'windows', holdSyncPreview: true });
  await page.goto('/settings');
  await page.evaluate(() => sessionStorage.setItem('fixture-sync', JSON.stringify({ connected: true, enabled: true })));
  await page.reload();
  await page.getByRole('link', { name: 'Storage & Sync', exact: true }).click();
  const reconnect = page.getByRole('button', { name: 'Reconnect', exact: true });
  await reconnect.click();
  await expect(page.getByText('Waiting for Google sign-in…')).toBeVisible();
  const syncCalls = () => page.evaluate(() => {
    const { __calls } = window as unknown as { __calls: { command: string }[] };
    return __calls.filter(({ command }) => command === 'catalogue_sync_run').length;
  });
  const before = await syncCalls();
  await page.evaluate(() => window.dispatchEvent(new Event('online')));
  await expect.poll(syncCalls).toBe(before + 1);
  await page.evaluate(() => {
    const fixture = window as unknown as { finishSyncPreview: (failure: string) => void };
    fixture.finishSyncPreview('The Google Drive connection was interrupted.');
  });
  await expect(page.getByRole('alert')).toContainText('The Google Drive connection was interrupted.');
  await expect(reconnect).toBeEnabled();
});

test('Android keeps pause across reload and disconnect requires explicit reconnection', async ({ page }) => {
  await page.setViewportSize({ width: 375, height: 812 });
  await installTauriFixture(page, { platform: 'android' });
  await page.goto('/settings');
  const syncTab = page.getByRole('link', { name: 'Storage & Sync', exact: true });
  await syncTab.click();
  await page.getByRole('button', { name: 'Connect Google Drive' }).click();
  await page.getByRole('button', { name: 'Merge and enable sync' }).click();
  await page.getByRole('button', { name: 'Pause', exact: true }).click();
  await expect(page.getByText('Paused', { exact: true })).toBeVisible();
  await page.reload();
  await syncTab.click();
  await page.getByRole('button', { name: 'Resume sync' }).click();
  await expect(page.getByRole('button', { name: 'Sync now' })).toBeEnabled();
  await page.getByRole('button', { name: 'Disconnect', exact: true }).click();
  await page.getByRole('dialog', { name: 'Disconnect Google Drive?' })
    .getByRole('button', { name: 'Disconnect', exact: true }).click();
  await expect(page.getByRole('button', { name: 'Reconnect Google Drive' })).toBeVisible();
  await expect(page.getByRole('button', { name: 'Resume sync' })).toHaveCount(0);
});
