import { expect, test } from '@playwright/test';
import { installTauriFixture } from './tauri';

test('diagnostics can be exported from settings', async ({ page }) => {
  await installTauriFixture(page);
  await page.goto('/settings/general');
  await page.locator('#tools summary').click();
  await page.getByRole('button', { name: 'Export diagnostics', exact: true }).click();
  await expect(page.getByText('Diagnostics saved.', { exact: true })).toBeVisible();
  expect(await page.evaluate(() => (window as any).__exportedDiagnostics)).toBe(
    '/backup/diagnostics.json',
  );
});

test('keeps the selected backup and other catalogue actions locked while reading a preview', async ({
  page,
}) => {
  await installTauriFixture(page);
  await page.goto('/settings/storage');
  await page.locator('#backup summary').click();
  await page.evaluate(() => {
    const app = window as any;
    const invoke = app.__TAURI_INTERNALS__.invoke;
    app.__TAURI_INTERNALS__.invoke = async (command: string, args: unknown) => {
      if (command === 'catalogue_preview')
        await new Promise<void>((resolve) => {
          app.finishPreview = resolve;
        });
      return invoke(command, args);
    };
  });
  const section = page.getByRole('region', { name: 'Catalogue backup and recovery' });
  const picker = section.getByRole('button', { name: 'Automatic backup' });
  await picker.click();
  await page.getByRole('option', { name: /daily/ }).click();
  const preview = section.getByRole('button', { name: 'Preview restore' });
  await preview.click();
  await expect(preview).toBeDisabled();
  await expect(picker).toBeDisabled();
  await expect(section.getByRole('button', { name: 'Import catalogue' })).toBeDisabled();
  await page.evaluate(() => (window as any).finishPreview());
  await expect(page.getByRole('dialog', { name: 'Restore catalogue' })).toBeVisible();
});

test('automatic backup restore requires a preview and explicit confirmation', async ({ page }) => {
  await page.setViewportSize({ width: 375, height: 640 });
  await installTauriFixture(page);
  await page.goto('/settings/storage');
  await page.locator('#backup summary').click();
  const section = page.getByRole('region', { name: 'Catalogue backup and recovery' });
  await section.getByRole('button', { name: 'Automatic backup' }).click();
  await page.getByRole('option', { name: /daily/ }).click();
  await section.getByRole('button', { name: 'Preview restore' }).click();
  const drawer = page.getByRole('dialog', { name: 'Restore catalogue' });
  await expect(drawer).toContainText('Metadata edits');
  expect(await page.evaluate(() => (window as any).__restoredCatalogue)).toBeUndefined();
  await drawer.getByRole('button', { name: 'Close dialog', exact: true }).click();
  await expect(drawer).not.toBeVisible();
  expect(await page.evaluate(() => (window as any).__restoredCatalogue)).toBeUndefined();
  await section.getByRole('button', { name: 'Preview restore' }).click();
  await page.getByRole('button', { name: 'Dismiss restore catalogue', exact: true }).click({
    position: { x: 10, y: 10 },
  });
  await expect(drawer).not.toBeVisible();
  expect(await page.evaluate(() => (window as any).__restoredCatalogue)).toBeUndefined();
  await section.getByRole('button', { name: 'Preview restore' }).click();
  await drawer.getByRole('button', { name: 'Confirm restore', exact: true }).click();
  await expect(drawer).not.toBeVisible();
  expect(await page.evaluate(() => (window as any).__restoredCatalogue)).toBe(true);
});

for (const width of [320, 375, 768, 1024, 1920]) {
  test(`catalogue recovery settings fit ${width}px and retain collections after repair`, async ({
    page,
  }, testInfo) => {
    await page.setViewportSize({ width, height: 800 });
    await installTauriFixture(page);
    await page.goto('/settings/storage');
    await page.locator('#backup summary').click();
    const section = page.getByRole('region', { name: 'Catalogue backup and recovery' });
    await expect(section.getByRole('button', { name: 'Export catalogue' })).toBeEnabled();
    await expect(section.getByRole('button', { name: 'Import catalogue' })).toBeEnabled();
    await page.locator('#integrity summary').click();
    const storage = page.getByRole('region', { name: 'Storage consistency' });
    await expect(storage.getByRole('button', { name: 'Repair storage' })).toBeDisabled();
    await storage.getByRole('button', { name: 'Check storage', exact: true }).click();
    await expect(storage.getByText(/Storage check complete/)).toBeVisible();
    await storage.getByRole('button', { name: 'Repair storage', exact: true }).click();
    await expect(storage.getByText(/Storage repair complete/)).toBeVisible();
    expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(
      width,
    );
    await testInfo.attach(`recovery-${width}`, {
      body: await page.screenshot({ path: `.svelte-kit/recovery-ui-${width}.png` }),
      contentType: 'image/png',
    });
    await page.goto('/collections');
    await expect(
      page.getByRole('row', { name: 'Play YouTube Fixture', exact: true }),
    ).toBeVisible();
  });
}

test('reloads the catalogue and Undo after a partially committed repair fails', async ({
  page,
}) => {
  await installTauriFixture(page);
  await page.goto('/settings/storage');
  await page.locator('#integrity summary').click();
  const storage = page.getByRole('region', { name: 'Storage consistency' });
  const check = storage.getByRole('button', { name: 'Check storage', exact: true });
  await check.click();
  await expect(storage.getByText(/Storage check complete/)).toBeVisible();
  await page.evaluate(() => {
    const app = window as any;
    const invoke = app.__TAURI_INTERNALS__.invoke;
    app.__TAURI_INTERNALS__.invoke = (command: string, args: { repair?: boolean }) => {
      if (command === 'catalogue_audit' && args.repair) {
        app.__calls.length = 0;
        return Promise.reject('Repair interrupted');
      }
      return invoke(command, args);
    };
  });
  await storage.getByRole('button', { name: 'Repair storage' }).click();
  await expect(page.getByText('Repair interrupted', { exact: true })).toBeVisible();
  await expect(check).toBeEnabled();
  await expect(storage.getByText(/Storage check complete/)).toHaveCount(0);
  expect(
    await page.evaluate(() =>
      (window as any).__calls.map(({ command }: { command: string }) => command),
    ),
  ).toEqual(expect.arrayContaining(['undo_history', 'playlist_catalogue']));
});

test('cancelling while the audit listener connects prevents the native job', async ({ page }) => {
  await installTauriFixture(page);
  await page.goto('/settings/storage');
  await page.locator('#integrity summary').click();
  await page.evaluate(() => {
    const app = window as any;
    const invoke = app.__TAURI_INTERNALS__.invoke;
    app.__TAURI_INTERNALS__.invoke = async (command: string, args: { event?: string }) => {
      if (command === 'plugin:event|listen' && args.event === 'catalogue-audit-progress')
        await new Promise<void>((resolve) => {
          app.connectAudit = resolve;
        });
      return invoke(command, args);
    };
  });
  const check = page.getByRole('button', { name: 'Check storage', exact: true });
  await check.click();
  await page.getByRole('button', { name: 'Cancel storage audit' }).click();
  await page.evaluate(() => (window as any).connectAudit());
  await expect(check).toBeEnabled();
  expect(
    await page.evaluate(() =>
      (window as any).__calls.some(({ command }: { command: string }) =>
        command.endsWith('catalogue_audit'),
      ),
    ),
  ).toBe(false);
});

test('audit exposes progress and cancellation while the settings page remains usable', async ({
  page,
}) => {
  await installTauriFixture(page, { auditDelay: 60_000 });
  await page.goto('/settings');
  await page.getByRole('link', { name: 'Storage & Sync', exact: true }).click();
  await page.locator('#integrity summary').click();
  const storage = page.getByRole('region', { name: 'Storage consistency' });
  await storage.getByRole('button', { name: 'Check storage', exact: true }).click();
  await expect(storage.getByRole('status', { name: 'Storage audit progress' })).toContainText(
    '3 / 100',
  );
  await page.goBack();
  await page.goForward();
  await storage.getByRole('button', { name: 'Cancel storage audit' }).click();
  await expect(storage.getByText('Storage check cancelled', { exact: false })).toBeVisible();
  await expect(storage.getByRole('button', { name: 'Check storage', exact: true })).toBeEnabled();
});

test('Windows library moves require confirmation and can be cancelled across navigation', async ({ page }) => {
  await installTauriFixture(page, { platform: 'windows' });
  await page.goto('/settings');
  await page.getByRole('link', { name: 'Storage & Sync', exact: true }).click();
  await page.getByRole('button', { name: 'Move library data' }).click();
  const dialog = page.getByRole('dialog', { name: 'Move library data?' });
  await expect(dialog).toContainText('D:/Music');
  await dialog.getByRole('button', { name: 'Move on next launch' }).click();
  await expect(page.getByText(/Move scheduled to D:\/Music/)).toBeVisible();
  await page.goBack();
  await page.goForward();
  await page.getByRole('button', { name: 'Cancel move' }).click();
  await expect(page.getByRole('button', { name: 'Move library data' })).toBeEnabled();
});
