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
  await expect(dialog.getByLabel(/album artist|genre|track number|disc number/i)).toHaveCount(0);
  await dialog.getByLabel('Title', { exact: true }).fill('Edited Song');
  await dialog.getByLabel('Alternative titles', { exact: true }).fill('Alternative\n別名');
  await dialog.getByLabel('Version', { exact: true }).fill('Live');
  await dialog.getByLabel('Artist aliases').fill('Alternative name');
  await dialog.getByLabel('Artist groups').fill('Official group');
  await dialog.getByLabel('Alternative release titles').fill('別アルバム');
  await dialog.getByLabel('Release year').fill('2020');
  await dialog.getByLabel('Recording').selectOption({ label: 'Original' });
  await dialog.getByLabel('Vocals').selectOption({ label: 'Instrumental' });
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
  await expect(
    page.getByRole('heading', { name: 'Collections', level: 2, exact: true }),
  ).not.toBeVisible();
  await switchPlayerMode(page, 'Full player');
  await page.reload();
  await expect(page.getByRole('row', { name: 'Resume Edited Song', exact: true })).toBeVisible();
  const calls = await page.evaluate(
    () => (window as unknown as { __calls: { command: string }[] }).__calls,
  );
  expect(
    calls.some((c) => ['update_track_tags', 'scan_music_folder', 'play_audio'].includes(c.command)),
  ).toBe(false);
  await page
    .getByRole('row', { name: 'Resume Edited Song', exact: true })
    .click({ button: 'right' });
  await page.getByRole('menuitem', { name: 'Edit Metadata' }).click();
  await expect(page.getByRole('dialog').getByLabel('Artist aliases')).toHaveValue(
    'Alternative name',
  );
  await expect(page.getByRole('dialog').getByLabel('Release year')).toHaveValue('2020');
});

test('Music titles stay separate from protected source titles across edits and reloads', async ({
  page,
}) => {
  await installTauriFixture(page, { metadataTitle: 'Music Source Title', metadataArtist: '' });
  await page.goto('/explore');
  await page.getByLabel('Search online').fill('song');
  await page.getByRole('button', { name: 'Search', exact: true }).click();
  const row = page.getByRole('row', { name: 'Play Music Source Title', exact: true });
  await expect(row).toBeVisible();
  await expect(
    page.getByRole('listitem').filter({ has: row }).getByText('Unknown Artist', { exact: true }),
  ).toBeVisible();
  await row.click({ button: 'right' });
  await page.getByRole('menuitem', { name: 'Add to collections', exact: true }).click();
  await row.click({ button: 'right' });
  await page.getByRole('menuitem', { name: 'Edit Metadata', exact: true }).click();
  const editor = page.getByRole('dialog');
  await expect(editor.getByLabel('Title', { exact: true })).toHaveValue('Music Source Title');
  await expect(editor.getByLabel('Artist', { exact: true })).toHaveValue('');
  await expect(editor.getByLabel(/raw|uploader/i)).toHaveCount(0);
  await editor.getByLabel('Title', { exact: true }).fill('My Music Title');
  await editor.getByRole('button', { name: 'Save metadata' }).click();
  await expect(editor).not.toBeVisible();
  await expect(page.getByText('Music Source Title', { exact: true })).toHaveCount(0);
  await page.getByRole('row', { name: 'Play My Music Title', exact: true }).click();
  const player = page.getByLabel('Music player');
  await expect(player.getByText('My Music Title', { exact: true })).toBeVisible();
  await expect(player.getByText('Unknown Artist', { exact: true })).toBeVisible();
  await page.getByRole('button', { name: 'Toggle Queue' }).click();
  await expect(page.getByRole('dialog').getByText('Unknown Artist', { exact: true })).toBeVisible();
  await page.keyboard.press('Escape');
  await page.goto('/collections');
  await page.reload();
  await expect(page.getByRole('row', { name: /My Music Title/, exact: false })).toBeVisible();
  const saved = await page.evaluate(
    () => JSON.parse(localStorage.getItem('__native_fixture')!).records['youtube:abcdefghijk'],
  );
  expect(saved).toMatchObject({
    title: 'My Music Title',
    rawTitle: 'Music Source Title',
    artist: '',
  });
  expect(saved).not.toHaveProperty('uploader');
});
