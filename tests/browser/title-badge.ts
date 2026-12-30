import { expect, type Locator } from '@playwright/test';

export async function expectTitleBadge(badge: Locator, truncated?: boolean) {
  await expect(badge).toBeInViewport();
  const title = badge.locator('..');
  expect(await title.evaluate((el) => el.tagName)).toMatch(/^(H3|P)$/);
  const text = title.locator(':scope > span').first();
  const { textBox, badgeBox } = await badge.evaluate((element) => ({
    textBox: element.parentElement!.querySelector('span')!.getBoundingClientRect().toJSON(),
    badgeBox: element.getBoundingClientRect().toJSON(),
  }));
  // Chromium can return fractional rounding noise for transformed ancestors.
  expect(badgeBox.width).toBeCloseTo(10, 2);
  expect(badgeBox.height).toBeCloseTo(10, 2);
  expect(badgeBox.x - textBox.x - textBox.width).toBeCloseTo(4, 0);
  expect(badgeBox.y - textBox.y).toBeCloseTo(2, 0);
  expect(badgeBox.y + badgeBox.height).toBeLessThan(textBox.y + textBox.height);
  await expect(badge).not.toHaveAttribute('tabindex');
  if (truncated !== undefined)
    expect(await text.evaluate((el) => el.scrollWidth > el.clientWidth)).toBe(truncated);
}
