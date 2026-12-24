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
  await page.goBack();
  await page.goForward();
  await expect(progress).toHaveText('Preparing the catalogue merge preview…');
  await page.evaluate(() => {
    (window as unknown as { finishSyncPreview: () => void }).finishSyncPreview();
  });
  await expect(page.getByRole('dialog', { name: 'Review catalogue merge' })).toBeVisible();
  await expect(progress).toBeHidden();
});

test('requires a separate upload decision when the connected Drive project has no history', async ({ page }) => {
  await installTauriFixture(page, { platform: 'windows', emptySyncProject: true });
  await page.goto('/settings');
  await page.getByRole('link', { name: 'Storage & Sync', exact: true }).click();
  const connect = page.getByRole('button', { name: 'Connect Google Drive', exact: true });
  await connect.click();
  const preview = page.getByRole('dialog', { name: 'Reconnect Google Drive' });
  await expect(preview.getByText(/start a new sync history/)).toBeVisible();
  await expect(preview.getByRole('row', { name: 'Collections 1 0' })).toBeVisible();
  await preview.getByRole('button', { name: 'Cancel' }).click();
  await connect.click();
  await preview.getByRole('button', { name: 'Upload this catalogue' }).click();
  await expect(page.getByRole('button', { name: 'Sync now' })).toBeVisible();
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
  const remove = page.getByRole('button', { name: 'Remove device a0123456' });
  await remove.click();
  const dialog = page.getByRole('dialog', { name: 'Remove device?' });
  await expect(dialog).toContainText('can reconnect to the same account');
  await dialog.getByRole('button', { name: 'Cancel' }).click();
  await remove.click();
  await dialog.getByRole('button', { name: 'Remove device' }).click();
  await expect(remove).toHaveCount(0);
  await expect(page.getByText('No other devices have confirmed a sync.')).toBeVisible();
});

test('connected Android resumes automatic sync after reload and can disconnect', async ({ page }) => {
  await installTauriFixture(page, { platform: 'android' });
  await page.goto('/settings/storage');
  await page.getByRole('button', { name: 'Connect Google Drive' }).click();
  await page.getByRole('button', { name: 'Merge and enable sync' }).click();
  await page.reload();
  const region = page.getByRole('region', { name: 'Google Drive sync' });
  await expect(region.getByRole('button', { name: 'Sync now' })).toBeEnabled();
  await expect(region.getByRole('button', { name: /Pause|Reconnect/ })).toHaveCount(0);
  await expect.poll(() => page.evaluate(() => {
    const { __calls } = window as unknown as { __calls: { command: string }[] };
    return __calls.some(({ command }) => command === 'catalogue_sync_run');
  })).toBe(true);
  await region.getByRole('button', { name: 'Disconnect' }).click();
  await page.getByRole('dialog', { name: 'Disconnect Google Drive?' })
    .getByRole('button', { name: 'Disconnect', exact: true }).click();
  await expect(region.getByRole('button', { name: 'Connect Google Drive' })).toBeVisible();
});

test('a linked catalogue syncs when connectivity returns with the window hidden', async ({ page }) => {
  await installTauriFixture(page, { platform: 'windows' });
  await page.goto('/settings/storage');
  await page.getByRole('button', { name: 'Connect Google Drive' }).click();
  await page.getByRole('button', { name: 'Merge and enable sync' }).click();
  await expect(page.getByRole('button', { name: 'Sync now' })).toBeEnabled();
  await page.evaluate(() => {
    const { __calls } = window as unknown as { __calls: { command: string }[] };
    __calls.length = 0;
    Object.defineProperty(document, 'visibilityState', { configurable: true, value: 'hidden' });
    window.dispatchEvent(new Event('online'));
  });
  await expect.poll(() => page.evaluate(() => {
    const { __calls } = window as unknown as { __calls: { command: string }[] };
    return __calls.some(({ command }) => command === 'catalogue_sync_run');
  })).toBe(true);
});
