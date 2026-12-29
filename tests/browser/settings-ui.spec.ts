import { expect, test } from '@playwright/test';
import { installTauriFixture } from './tauri';

for (const width of [320, 1440]) {
  test(`search opens a collapsed setting and retains the query on Back at ${width}px`, async ({ page }) => {
    await page.setViewportSize({ width, height: 800 });
    await installTauriFixture(page, { platform: 'windows' });
    await page.goto('/settings');
    const search = page.getByRole('searchbox', { name: 'Search settings' });
    await search.fill('gpu');
    await page.getByRole('link', { name: /Use GPU for extraction/ }).click();
    await expect(page.getByRole('checkbox', { name: 'Use GPU for extraction' })).toBeInViewport();
    await page.goBack();
    await expect(search).toHaveValue('gpu');
    await page.getByRole('button', { name: 'Clear search' }).click();
    await expect(page.getByRole('navigation', { name: 'Settings categories' })).toBeVisible();
  });
}

test('mobile search skips desktop features and opens backup controls', async ({ page }) => {
  await installTauriFixture(page, { platform: 'android' });
  await page.goto('/settings');
  const search = page.getByRole('searchbox', { name: 'Search settings' });
  await search.fill('gpu');
  await expect(page.getByText(/No matching settings/)).toBeVisible();
  await search.fill('restore');
  await page.getByRole('link', { name: /Catalogue backup/ }).click();
  await expect(page.getByRole('button', { name: 'Export catalogue' })).toBeVisible();
});

test('Settings uses the Home width and a single column on wide screens', async ({ page }) => {
  await page.setViewportSize({ width: 1920, height: 1080 });
  await installTauriFixture(page, { platform: 'windows' });
  await page.goto('/');
  const content = page.locator('.page-content');
  await expect(content).toBeVisible();
  const homeWidth = await content.evaluate(element => element.clientWidth);
  await page.goto('/settings');
  const categories = page.getByRole('navigation', { name: 'Settings categories' });
  await expect(categories.getByRole('link', { name: 'General' })).toBeVisible();
  await expect(categories.getByRole('link', { name: 'About Resonance' })).toHaveCount(0);
  const rows = await categories.getByRole('link').evaluateAll(links =>
    links.map(link => link.getBoundingClientRect().left));
  expect(new Set(rows).size).toBe(1);
  expect(await content.evaluate(element => element.clientWidth)).toBe(homeWidth);
  await categories.getByRole('link', { name: 'General' }).click();
  await expect(page.getByRole('heading', { name: 'General' })).toBeVisible();
  expect(await content.evaluate(element => element.clientWidth)).toBe(homeWidth);
});
