import { expect, test } from '@playwright/test';
import { installTauriFixture } from './tauri';

for (const width of [320, 375, 768, 1024, 1920]) {
  test(`catalogue recovery settings fit ${width}px and retain collections after repair`, async ({
    page,
  }, testInfo) => {
    await page.setViewportSize({ width, height: 800 });
    await installTauriFixture(page);
    await page.goto('/settings');
    const section = page.getByRole('region', { name: 'Catalogue backup and recovery' });
    await expect(section.getByRole('button', { name: 'Export catalogue' })).toBeEnabled();
    await expect(section.getByRole('button', { name: 'Import catalogue' })).toBeEnabled();
    const storage = page.getByRole('region', { name: 'Storage consistency' });
    await expect(storage.getByRole('button', { name: 'Repair storage' })).toBeDisabled();
    await storage.getByRole('button', { name: 'Check storage', exact: true }).click();
    await expect(storage.getByText(/Pemeriksaan selesai/)).toBeVisible();
    await storage.getByRole('button', { name: 'Repair storage', exact: true }).click();
    await expect(storage.getByText(/Perbaikan selesai/)).toBeVisible();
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

test('audit exposes progress and cancellation while the settings page remains usable', async ({
  page,
}) => {
  await installTauriFixture(page, { auditDelay: 60_000 });
  await page.goto('/settings');
  const storage = page.getByRole('region', { name: 'Storage consistency' });
  await storage.getByRole('button', { name: 'Check storage', exact: true }).click();
  await expect(storage.getByRole('status', { name: 'Storage audit progress' })).toContainText(
    '3 / 100',
  );
  await storage.getByRole('button', { name: 'Cancel storage audit' }).click();
  await expect(storage.getByText('Pemeriksaan dibatalkan', { exact: false })).toBeVisible();
  await expect(storage.getByRole('button', { name: 'Check storage', exact: true })).toBeEnabled();
});
