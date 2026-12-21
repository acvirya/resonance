import { expect, test } from '@playwright/test';
import { installTauriFixture } from './tauri';

test('builds without a release trust key cannot check or install updates', async ({ page }) => {
  await installTauriFixture(page);
  await page.goto('/settings/general');
  const updates = page.getByRole('region', { name: 'Application updates' });
  await expect(
    updates.getByRole('button', { name: 'Check for updates', exact: true }),
  ).toBeDisabled();
  await expect(updates).toContainText('Signed updates are unavailable');
});
for (const width of [320, 375, 768, 1024, 1920]) {
  test(`update review fits ${width}px and cancellation does not install`, async ({ page }) => {
    await page.setViewportSize({ width, height: 800 });
    await installTauriFixture(page, { updateConfigured: true });
    await page.goto('/settings/general');
    await page.getByRole('button', { name: 'Check for updates', exact: true }).click();
    const review = page.getByRole('dialog', { name: 'Application update', exact: true });
    await expect(review).toContainText('Update Resonance 0.2.0');
    await expect(review).toContainText('Release notes');
    expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(
      width,
    );
    await review.getByRole('button', { name: 'Close dialog', exact: true }).click();
    await expect(review).not.toBeVisible();
    expect(await page.evaluate(() => (window as any).__installedOffer)).toBeUndefined();
    await page.getByRole('button', { name: 'Review 0.2.0', exact: true }).click();
    await review.getByRole('button', { name: 'Verify and install', exact: true }).click();
    await expect(review).not.toBeVisible();
    expect(await page.evaluate(() => (window as any).__installedOffer)).toBe('reviewed-release');
  });
}
test('rollback describes catalogue limits and failed verification retains the review', async ({
  page,
}) => {
  await installTauriFixture(page, { updateConfigured: true, updateInstallFailure: true });
  await page.goto('/settings/general');
  await page.getByRole('button', { name: 'Check rollback', exact: true }).click();
  const review = page.getByRole('dialog', { name: 'Application update', exact: true });
  await expect(review).toContainText('Rollback Resonance 0.0.9');
  await expect(review).toContainText('Your catalogue stays on its current schema.');
  await review.getByRole('button', { name: 'Verify and install', exact: true }).click();
  await expect(page.getByText('Signature verification failed', { exact: true })).toBeVisible();
  await expect(
    review.getByRole('button', { name: 'Verify and install', exact: true }),
  ).toBeEnabled();
});
