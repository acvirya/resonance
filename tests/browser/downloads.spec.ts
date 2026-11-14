import { expect, test } from '@playwright/test';
import { installTauriFixture } from './tauri';

test('restores interrupted downloads after reload and waits for an explicit resume', async ({
  page,
}) => {
  await installTauriFixture(page, { downloadDelay: 60_000 });
  await page.goto('/collections');
  await page.getByRole('button', { name: 'Actions for YouTube Fixture', exact: true }).click();
  await page.getByRole('menuitem', { name: 'Download YouTube Fixture', exact: true }).click();
  await page.getByRole('link', { name: 'Open Downloads', exact: true }).click();
  await expect(page.getByLabel('Cancel download YouTube Fixture')).toBeVisible();
  await page.reload();
  await expect(page.getByRole('button', { name: 'Resume interrupted downloads' })).toBeVisible();
  await expect(page.getByRole('button', { name: 'Cancel all downloads' })).toBeDisabled();
  await page.getByRole('button', { name: 'Resume interrupted downloads' }).click();
  await expect(page.getByLabel('Cancel download YouTube Fixture')).toBeVisible();
  await page.getByRole('button', { name: 'Cancel all downloads' }).click();
});

test('playlist downloads share a bounded queue with cancellation, retry, and offline deletion', async ({
  page,
}) => {
  await page.setViewportSize({ width: 375, height: 800 });
  await installTauriFixture(page, { downloadDelay: 4000, downloadFailures: 1 });
  await page.addInitScript(() =>
    localStorage.setItem(
      'resonance.v1.playlists',
      JSON.stringify([
        {
          id: 'batch',
          name: 'Offline mix',
          tracks: Array.from({ length: 5 }, (_, n) => ({
            id: `youtube:abcdefghij${n}`,
            youtubeId: `abcdefghij${n}`,
            source: 'youtube',
            title: `Song ${n}`,
            duration: 30,
          })),
        },
      ]),
    ),
  );
  await page.goto('/playlists/batch');
  await page.getByRole('button', { name: 'Download playlist', exact: true }).click();
  await page
    .getByRole('navigation', { name: 'Bottom navigation' })
    .getByRole('link', { name: 'Library', exact: true })
    .click();
  await page.getByRole('link', { name: 'Downloads', exact: true }).click();
  await expect(page.getByLabel('Retry download Song 0')).toBeVisible();
  await expect(page.getByLabel('Cancel download Song 4')).toBeVisible();
  await page.getByLabel('Cancel download Song 4').click();
  await expect(page.getByLabel('Retry download Song 4')).toBeVisible();
  await page.getByRole('button', { name: 'Cancel all downloads' }).click();
  await expect(page.getByRole('button', { name: 'Cancel all downloads' })).toBeDisabled();
  await page.getByLabel('Retry download Song 0').click();
  await expect(page.getByText('Song 0', { exact: true })).toHaveCount(1);
  await expect(page.getByLabel('Download progress for Song 0')).toHaveAttribute('value', '50');
  await expect(page.getByLabel('Delete download Song 0')).toBeEnabled({ timeout: 10000 });
  expect(
    await page.evaluate(() => (window as unknown as { __maxDownloads: number }).__maxDownloads),
  ).toBe(2);
  await page.getByLabel('Delete download Song 0').click();
  await expect(page.getByLabel('Delete download Song 0')).toBeDisabled();
  await page.goto('/collections');
  await expect(page.getByRole('row', { name: 'Play Song 0', exact: true })).toBeVisible();
});
