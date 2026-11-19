import { expect, test } from '@playwright/test';
import { installTauriFixture } from './tauri';

test('Downloaded replaces the Collections offline filter and queue skips unavailable tracks', async ({
  page,
  context,
}) => {
  await installTauriFixture(page, { trackCount: 3 });
  await page.goto('/collections');
  await expect(page.getByRole('button', { name: 'Tersedia offline' })).toHaveCount(0);
  await page.goto('/downloads');
  await expect(page.getByRole('tab', { name: 'Downloaded', exact: true })).toHaveAttribute(
    'aria-selected',
    'true',
  );
  await expect(page.getByRole('row', { name: /^Play / })).toHaveCount(0);
  await page.goto('/collections');
  await page.getByRole('button', { name: 'Actions for Song 00000', exact: true }).click();
  await page.getByRole('menuitem', { name: 'Download Song 00000', exact: true }).click();
  await expect(page.getByRole('img', { name: 'Available offline' })).toBeVisible();
  await page.goto('/downloads');
  await expect(page.getByRole('row', { name: /^Play / })).toHaveCount(1);
  await page.goto('/collections');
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
  await expect.poll(() =>
    page.evaluate(() =>
      (window as any).__calls
        .filter((call: any) => call.command === 'available_audio_ids')
        .map((call: any) => call.args.ids.length),
    ),
  ).toEqual([2, 1]);
  expect(
    await page.evaluate(
      () =>
        (window as any).__calls.filter((call: any) => call.command === 'online_metadata').length,
    ),
  ).toBe(before);
  await context.setOffline(false);
});
