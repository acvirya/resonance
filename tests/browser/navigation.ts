import { expect, type Page } from '@playwright/test';

export async function navigate(page: Page, name: string) {
  const category = ['Recents', 'Collections', 'Favorites', 'Playlists', 'Downloads'].includes(name);
  if (category) await page.getByRole('link', { name: 'Library', exact: true }).click();
  await page.getByRole('link', { name, exact: true }).click();
  const navigation = page.getByRole('navigation', {
    name: page.viewportSize()!.width < 768 ? 'Bottom navigation' : 'Main navigation',
    exact: true,
  });
  await expect(
    navigation.getByRole('link', { name: category ? 'Library' : name, exact: true }),
  ).toHaveAttribute('aria-current', 'page');
}
