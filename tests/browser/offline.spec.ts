import { expect, test } from '@playwright/test';
import { installTauriFixture } from './tauri';

test('offline filter reflects downloads and queue skips online tracks while disconnected', async ({
  page,
  context,
}) => {
  await installTauriFixture(page, { trackCount: 3 });
  await page.goto('/collections');
  await page.getByRole('button', { name: 'Tersedia offline' }).click();
  await expect(page.getByRole('row', { name: /^Play / })).toHaveCount(0);
  await page.getByRole('button', { name: 'Tersedia offline' }).click();
  await page.getByRole('button', { name: 'Actions for Song 00000', exact: true }).click();
  await page.getByRole('menuitem', { name: 'Download Song 00000', exact: true }).click();
  await expect(page.getByRole('img', { name: 'Available offline' })).toBeVisible();
  await page.getByRole('button', { name: 'Tersedia offline' }).click();
  await expect(page.getByRole('row', { name: /^Play / })).toHaveCount(1);
  await page.getByRole('button', { name: 'Tersedia offline' }).click();
  await expect(page.getByRole('row', { name: /^Play / })).toHaveCount(3);
  await page.getByRole('row', { name: 'Play Song 00000', exact: true }).click();
  await page.getByRole('button', { name: 'Actions for Song 00001', exact: true }).click();
  await page.getByRole('menuitem', { name: 'Queue Last', exact: true }).click();
  // Keep fixture HTTP audio reachable while reporting the platform's offline event.
  await page.evaluate(() => {
    Object.defineProperty(navigator, 'onLine', { configurable: true, get: () => false });
    window.dispatchEvent(new Event('offline'));
  });
  const before = await page.evaluate(
    () => (window as any).__calls.filter((call: any) => call.command === 'online_metadata').length,
  );
  await page.locator('footer').getByRole('button', { name: 'Next', exact: true }).click();
  await expect(page.getByText('Mode offline: lagu tanpa audio tersimpan dilewati.')).toBeVisible();
  expect(
    await page.evaluate(
      () =>
        (window as any).__calls.filter((call: any) => call.command === 'online_metadata').length,
    ),
  ).toBe(before);
  await context.setOffline(false);
});
