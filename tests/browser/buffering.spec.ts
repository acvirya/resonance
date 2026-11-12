import { expect, test } from '@playwright/test';
import { installTauriFixture } from './tauri';

test('mid-track buffering uses the playback spinner without resetting the seek position', async ({
  page,
}) => {
  await installTauriFixture(page);
  await page.goto('/collections');
  await page.getByRole('row', { name: 'Play YouTube Fixture', exact: true }).click();
  await expect(
    page.locator('footer').getByRole('button', { name: 'Pause', exact: true }),
  ).toBeEnabled();
  await page.evaluate(() => {
    const descriptor = Object.getOwnPropertyDescriptor(HTMLMediaElement.prototype, 'currentTime')!;
    Object.defineProperty(HTMLMediaElement.prototype, 'currentTime', {
      configurable: true,
      get() {
        return 8;
      },
      set(value) {
        descriptor.set!.call(this, value);
      },
    });
  });
  await expect(
    page.locator('footer').getByRole('button', { name: 'Buffering audio' }),
  ).toHaveAttribute('aria-busy', 'true', { timeout: 10000 });
  await page.locator('footer').getByRole('button', { name: 'Buffering audio' }).click();
  await expect(
    page.locator('footer').getByRole('button', { name: 'Play', exact: true }),
  ).toBeEnabled();
});
