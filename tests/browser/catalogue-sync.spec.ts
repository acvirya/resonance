import { expect, test } from '@playwright/test';
import { installTauriFixture } from './tauri';

for (const initialSyncRead of ['busy', 'error'] as const) {
  test(`recovers from an initial ${initialSyncRead} sync status without leaving Settings`, async ({ page }) => {
    await installTauriFixture(page, { platform: 'windows', initialSyncRead });
    await page.goto('/settings/storage');
    if (initialSyncRead === 'error') {
      await expect(page.getByRole('alert')).toContainText('Sync status unavailable');
      await page.getByRole('button', { name: 'Refresh sync status' }).click();
    }
    await expect(page.getByRole('button', { name: 'Connect Google Drive' })).toBeEnabled();
  });
}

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
  await page.locator('#devices summary').click();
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

test('connected Android respects the daily interval after reload and can sync manually', async ({ page }) => {
  await installTauriFixture(page, { platform: 'android' });
  await page.goto('/settings/storage');
  await page.getByRole('button', { name: 'Connect Google Drive' }).click();
  await page.getByRole('button', { name: 'Merge and enable sync' }).click();
  await page.reload();
  const region = page.getByRole('region', { name: 'Google Drive sync' });
  await expect(region.getByRole('button', { name: 'Sync now' })).toBeEnabled();
  await expect(region.getByRole('button', { name: /Pause|Reconnect/ })).toHaveCount(0);
  const runs = () => page.evaluate(() => {
    const { __calls } = window as unknown as { __calls: { command: string }[] };
    return __calls.filter(({ command }) => command === 'catalogue_sync_run').length;
  });
  const before = await runs();
  await page.evaluate(() => window.dispatchEvent(new Event('online')));
  expect(await runs()).toBe(before);
  await region.getByRole('button', { name: 'Sync now' }).click();
  await expect.poll(runs).toBe(before + 1);
  await region.getByRole('button', { name: 'Disconnect' }).click();
  await page.getByRole('dialog', { name: 'Disconnect Google Drive?' })
    .getByRole('button', { name: 'Disconnect', exact: true }).click();
  await expect(region.getByRole('button', { name: 'Connect Google Drive' })).toBeVisible();
});

test('reconnection with a hidden window triggers sync only after the daily interval', async ({ page }) => {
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
  const count = () => page.evaluate(() => {
    const { __calls } = window as unknown as { __calls: { command: string }[] };
    return __calls.filter(({ command }) => command === 'catalogue_sync_run').length;
  });
  expect(await count()).toBe(0);
  await page.clock.setFixedTime(new Date(Date.now() + 86_400_000 + 60_000));
  await page.evaluate(() => window.dispatchEvent(new Event('online')));
  await expect.poll(count).toBe(1);
});

test('waits for preview cancellation before allowing a second connection', async ({ page }) => {
  await installTauriFixture(page, { platform: 'windows' });
  await page.goto('/settings/storage');
  const connect = page.getByRole('button', { name: 'Connect Google Drive' });
  await connect.click();
  const preview = page.getByRole('dialog', { name: 'Review catalogue merge' });
  await expect(preview).toBeVisible();
  await page.evaluate(() => {
    const app = window as any;
    const api = app.__TAURI_INTERNALS__;
    const invoke = api.invoke;
    api.invoke = async (command: string, args: unknown) => {
      if (command === 'catalogue_sync_cancel_preview') {
        await new Promise<void>((resolve) => { app.finishCancellation = resolve; });
      }
      return invoke(command, args);
    };
  });
  await preview.getByRole('button', { name: 'Cancel' }).click();
  await expect(preview).toBeHidden();
  await expect(connect).toBeDisabled();
  await page.evaluate(() => (window as any).finishCancellation());
  await connect.click();
  await expect(preview).toBeVisible();
});

test('recovers a failed status refresh after a successful merge without repeating it', async ({ page }) => {
  await installTauriFixture(page, { platform: 'windows' });
  await page.goto('/settings/storage');
  await page.getByRole('button', { name: 'Connect Google Drive' }).click();
  const preview = page.getByRole('dialog', { name: 'Review catalogue merge' });
  await expect(preview).toBeVisible();
  await page.evaluate(() => {
    const api = (window as any).__TAURI_INTERNALS__;
    const invoke = api.invoke;
    api.invoke = (command: string, args: unknown) => {
      if (command !== 'catalogue_sync_status') return invoke(command, args);
      api.invoke = invoke;
      return Promise.reject(new Error('Status temporarily unavailable'));
    };
  });
  await preview.getByRole('button', { name: 'Merge and enable sync' }).click();
  await expect(preview).toBeHidden();
  await page.getByRole('button', { name: 'Refresh sync status' }).click();
  await expect(page.getByRole('button', { name: 'Sync now' })).toBeEnabled();
});
