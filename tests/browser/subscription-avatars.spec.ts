import { readFileSync } from 'node:fs';
import { test, expect } from '@playwright/test';
import { installTauriFixture } from './tauri';

const first = 'UC1234567890123456789012';
const second = 'UC2222222222222222222222';
const png = (size: number) =>
  'data:image/png;base64,' + readFileSync(`src-tauri/icons/${size}x${size}.png`).toString('base64');

test('subscription pictures survive losing the search results and refresh independently', async ({ page }) => {
  await installTauriFixture(page);
  const initial = 'https://yt3.googleusercontent.com/first';
  await page.route(initial, (route) => route.fulfill({ path: 'src-tauri/icons/32x32.png' }));
  await page.goto('/explore?tab=artists');
  await page.evaluate((url) => sessionStorage.setItem('fixture-search-avatar', url), initial);
  const search = page.getByRole('searchbox', { name: 'Search online' });
  await search.fill('fixture artist');
  await search.press('Enter');
  await page.getByRole('link', { name: 'Fixture Artist YouTube Music' }).click();
  await page.getByRole('button', { name: 'Subscribe', exact: true }).click();
  await expect(page.getByRole('button', { name: 'Unsubscribe' })).toBeEnabled();

  await page.evaluate(({ id, image }) => {
    sessionStorage.removeItem('fixture-search-avatar');
    sessionStorage.setItem('subscription:' + id, 'Other Artist');
    sessionStorage.setItem('subscribed-at:' + id, String(Date.now() + 1000));
    sessionStorage.setItem('subscription-avatar:' + id, image);
  }, { id: second, image: png(32) });
  await page.goto('/explore');
  await page.getByRole('button', { name: 'Clear search' }).click();
  const image = (name: string) => page.getByRole('link', { name: new RegExp(name + '.*Subscribed') }).locator('img');
  const width = (name: string) => image(name).evaluate((img: HTMLImageElement) => img.naturalWidth);
  await expect(image('Fixture Artist')).toHaveAttribute('src', initial);
  await expect.poll(() => width('Other Artist')).toBe(32);

  await page.evaluate(({ id, image }) => {
    sessionStorage.setItem('subscription-avatar:' + id, image);
    (window as unknown as { __emitNative(event: string, payload: unknown): void })
      .__emitNative('subscription-news-updated', id);
  }, { id: first, image: png(128) });
  await expect.poll(() => width('Fixture Artist')).toBe(128);
  await expect.poll(() => width('Other Artist')).toBe(32);

  await page.reload();
  await expect.poll(() => width('Fixture Artist')).toBe(128);
  await page.getByRole('link', { name: /Fixture Artist.*Subscribed/ }).click();
  await expect(page.locator('header.page-header img')).toHaveAttribute('src', png(128));
  await page.getByRole('link', { name: 'Settings', exact: true }).click();
  await page.getByRole('link', { name: 'Subscriptions', exact: true }).click();
  const rows = page.getByRole('list', { name: 'Subscribed channels' }).getByRole('listitem');
  await expect(rows.filter({ hasText: 'Fixture Artist' }).locator('img')).toHaveAttribute('src', png(128));
  await expect(rows.filter({ hasText: 'Other Artist' }).locator('img')).toHaveAttribute('src', png(32));
});
