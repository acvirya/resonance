import { test, expect } from '@playwright/test';
import { installTauriFixture } from './tauri';
import { switchPlayerMode } from './player-mode';

test('edits catalogue metadata without writing audio and controls YouTube playback', async ({
  page,
}) => {
  await installTauriFixture(page);
  await page.goto('/collections');
  await expect(page.getByRole('button', { name: 'Scan Folder' })).toHaveCount(0);
  const row = page.getByRole('row', { name: 'Play YouTube Fixture', exact: true });
  await expect(row).toBeVisible();
  await page.getByLabel('Search tracks').fill('YouTube');
  await expect(row).toBeVisible();
  await row.click({ button: 'right' });
  await page.getByRole('menuitem', { name: 'Edit Metadata' }).click();
  const dialog = page.getByRole('dialog');
  await dialog.getByLabel('Title', { exact: true }).fill('Edited Song');
  await dialog.getByRole('button', { name: 'Save metadata' }).click();
  await expect(dialog).not.toBeVisible();
  await page.getByLabel('Clear search').click();
  await page.getByRole('row', { name: 'Play Edited Song', exact: true }).click();
  await expect(page.getByRole('row', { name: 'Pause Edited Song', exact: true })).toBeVisible();
  await page.getByRole('button', { name: 'Mute', exact: true }).click();
  await expect(page.getByRole('button', { name: 'Unmute', exact: true })).toBeVisible();
  // Stop remains available through the native tray/media controls.
  await page.evaluate(() => {
    (window as unknown as { __emitNative(event: string, payload: unknown): void }).__emitNative(
      'media-control',
      'stop',
    );
  });
  await expect(page.getByRole('row', { name: 'Resume Edited Song', exact: true })).toBeVisible();
  await switchPlayerMode(page, 'Mini player');
  await expect(page.getByRole('heading', { name: 'Collections', level: 2, exact: true })).not.toBeVisible();
  await switchPlayerMode(page, 'Full player');
  await page.reload();
  await expect(page.getByRole('row', { name: 'Resume Edited Song', exact: true })).toBeVisible();
  const calls = await page.evaluate(
    () => (window as unknown as { __calls: { command: string }[] }).__calls,
  );
  expect(
    calls.some((c) => ['update_track_tags', 'scan_music_folder', 'play_audio'].includes(c.command)),
  ).toBe(false);
});
