import { expect, test } from '@playwright/test';
import { installTauriFixture } from './tauri';

test('builds without a release trust key cannot check or install updates', async ({ page }) => {
  await installTauriFixture(page, { platform: 'windows' });
  await page.goto('/settings/general');
  await page.locator('#updates summary').click();
  const updates = page.getByRole('region', { name: 'Application updates' });
  await expect(
    updates.getByRole('button', { name: 'Check for updates', exact: true }),
  ).toBeDisabled();
  await expect(updates).toContainText('Signed updates are unavailable');
});
test('retries startup without losing offers or subscribing twice', async ({ page }) => {
  await installTauriFixture(page, { platform: 'windows', updateConfigured: true });
  await page.addInitScript(() => {
    const bridge = (window as any).__TAURI_INTERNALS__;
    const invoke = bridge.invoke;
    let first = true;
    bridge.invoke = (command: string, args: unknown) => {
      if (command === 'update_status' && first) {
        first = false;
        return Promise.reject('Temporarily unavailable');
      }
      return invoke(command, args);
    };
  });
  await page.goto('/settings/general');
  await page.locator('#updates summary').click();
  const retry = page.getByRole('button', { name: 'Retry update status' });
  await expect(retry).toBeVisible();
  await page.evaluate(() =>
    (window as any).__emitNative('update-available', {
      id: 'scheduled-release',
      version: '0.2.1',
      notes: '',
      rollback: false,
    }),
  );
  await retry.click();
  await expect(page.getByRole('button', { name: 'Review 0.2.1' })).toBeEnabled();
  await expect(page.getByRole('button', { name: 'Check for updates' })).toBeEnabled();
  expect(
    await page.evaluate(
      () =>
        (window as any).__calls.filter(
          (call: { command: string; args: { event?: string } }) =>
            call.command === 'plugin:event|listen' && call.args.event === 'update-available',
        ).length,
    ),
  ).toBe(1);
});

test('General checks for updates and reopens an offer after cancellation', async ({ page }) => {
  await installTauriFixture(page, { platform: 'windows', updateConfigured: true });
  await page.goto('/settings/general');
  await page.locator('#updates summary').click();
  await expect(page.getByText('0.1.2-rc.3', { exact: true })).toBeVisible();
  await page.getByRole('button', { name: 'Check for updates', exact: true }).click();
  const review = page.getByRole('dialog', { name: 'Application update', exact: true });
  await review.getByRole('button', { name: 'Close dialog', exact: true }).click();
  await page.getByRole('button', { name: 'Review 0.2.0', exact: true }).click();
  await review.getByRole('button', { name: 'Verify and install', exact: true }).click();
  await expect.poll(() => page.evaluate(() => (window as any).__installedOffer)).toBe('reviewed-release');
});

for (const width of [320, 375, 768, 1024, 1920]) {
  test(`update review fits ${width}px and cancellation does not install`, async ({ page }) => {
    await page.setViewportSize({ width, height: 800 });
    await installTauriFixture(page, { platform: 'windows', updateConfigured: true });
    await page.goto('/settings/general');
    await page.locator('#updates summary').click();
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
  await installTauriFixture(page, {
    platform: 'windows',
    updateConfigured: true,
    updateInstallFailure: true,
  });
  await page.goto('/settings/general');
  await page.locator('#updates summary').click();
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

test('a background update can be reviewed from Home without interrupting playback', async ({
  page,
}) => {
  await installTauriFixture(page, { platform: 'windows', updateConfigured: true });
  await page.goto('/');
  await expect
    .poll(() =>
      page.evaluate(() =>
        (window as any).__calls.some(
          (call: { command: string }) => call.command === 'update_status',
        ),
      ),
    )
    .toBe(true);
  const announce = () =>
    page.evaluate(() =>
      (window as any).__emitNative('update-available', {
        id: 'scheduled-release',
        version: '0.2.0',
        notes: 'New features',
        rollback: false,
      }),
    );
  await announce();
  const action = page.getByRole('button', { name: 'Review update', exact: true });
  const review = page.getByRole('dialog', { name: 'Application update', exact: true });
  await expect(action).toBeVisible();
  await expect(review).toHaveCount(0);
  await action.click();
  await expect(review).toContainText('New features');
  await review.getByRole('button', { name: 'Cancel', exact: true }).click();
  await expect(review).toHaveCount(0);
  await announce();
  await expect(action).toHaveCount(0);
  await page.getByRole('link', { name: 'Settings', exact: true }).click();
  await page.getByRole('link', { name: 'General', exact: true }).click();
  await page.locator('#updates summary').click();
  await page.getByRole('button', { name: 'Review 0.2.0' }).click();
  await expect(review).toBeVisible();
  expect(await page.evaluate(() => (window as any).__installedOffer)).toBeUndefined();
});

test('Android offers the matching GitHub release without rollback or installer IPC', async ({
  page,
}) => {
  await page.setViewportSize({ width: 320, height: 800 });
  await installTauriFixture(page, { platform: 'android', updateConfigured: true });
  await page.goto('/settings/general');
  await page.locator('#updates summary').click();
  const settings = page.getByRole('region', { name: 'Application updates' });
  await settings.getByRole('button', { name: 'Check for updates' }).click();
  await expect(settings.getByRole('button', { name: 'Check rollback' })).toHaveCount(0);
  const review = page.getByRole('dialog', { name: 'Application update', exact: true });
  await expect(review).toContainText('Update Resonance 0.1.3-beta.1');
  await review.getByRole('button', { name: 'Open GitHub release' }).click();
  await expect(review).toHaveCount(0);
  expect(await page.evaluate(() => (window as any).__openedRelease)).toBe('reviewed-release');
  expect(await page.evaluate(() => (window as any).__installedOffer)).toBeUndefined();
});
