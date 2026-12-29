import { test, expect } from '@playwright/test';
import { installTauriFixture } from './tauri';
import { switchPlayerMode } from './player-mode';

test('dismisses catalogue dialogs by their close button or backdrop without saving', async ({
  page,
}) => {
  await page.setViewportSize({ width: 375, height: 640 });
  await installTauriFixture(page, { platform: 'windows' });
  await page.goto('/collections');
  const row = page.getByRole('row', { name: 'Play YouTube Fixture', exact: true });
  const titleBar = page.locator('header[aria-label="Title bar"]');
  const backdrop = page.getByRole('button', { name: 'Cancel dialog' });
  const belowTitleBar = async () => {
    const barBounds = (await titleBar.boundingBox())!;
    expect((await backdrop.boundingBox())!.y).toBe(barBounds.y + barBounds.height);
    const windowMenu = titleBar.getByRole('button', { name: 'Resonance menu' });
    await windowMenu.click();
    await page.getByRole('menuitem', { name: 'Mini player' }).click({ trial: true });
    await windowMenu.click();
    await titleBar.getByRole('button', { name: 'Minimize', exact: true }).click();
  };
  for (const closeWith of ['button', 'backdrop']) {
    await row.click({ button: 'right' });
    await page.getByRole('menuitem', { name: 'Track details' }).click();
    await page.getByRole('button', { name: 'Edit metadata', exact: true }).click();
    await expect(page.getByRole('dialog', { name: 'Track details' })).toHaveCount(0);
    const dialog = page.getByRole('dialog', { name: 'Edit Metadata' });
    const title = dialog.getByLabel('Title', { exact: true });
    await expect(title).not.toBeFocused();
    await belowTitleBar();
    await expect(dialog).toBeVisible();
    await title.fill('Discard this title');
    const description = dialog.getByLabel('Context description');
    const extract = dialog.getByRole('button', { name: 'Extract with AI' });
    await description.scrollIntoViewIfNeeded();
    expect((await extract.boundingBox())!.y).toBeGreaterThan((await description.boundingBox())!.y);
    if (closeWith === 'button') await dialog.getByRole('button', { name: 'Close dialog' }).click();
    else await backdrop.click({ position: { x: 3, y: 3 } });
    await expect(dialog).toBeHidden();
    await expect(row).toBeVisible();
  }

  await row.click({ button: 'right' });
  await page.getByRole('menuitem', { name: 'Remove from collections', exact: true }).click();
  const removal = page.getByRole('alertdialog', { name: 'Remove from Collections?' });
  await expect(removal.getByRole('button', { name: 'Cancel', exact: true })).toBeFocused();
  await belowTitleBar();
  await expect(removal).toBeVisible();
  await backdrop.click({ position: { x: 3, y: 3 } });
  await expect(removal).toBeHidden();
  await expect(row).toBeVisible();
});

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
  await page.getByRole('menuitem', { name: 'Track details' }).click();
  await page.getByRole('button', { name: 'Edit metadata', exact: true }).click();
  const dialog = page.getByRole('dialog');
  await expect(dialog.getByLabel(/album artist|genre|track number|disc number/i)).toHaveCount(0);
  await dialog.getByLabel('Title', { exact: true }).fill('Edited Song');
  await dialog.getByRole('button', { name: 'Add title' }).click();
  await dialog.getByLabel('Title 2', { exact: true }).fill('Alternative');
  await dialog.getByLabel('Language 2').fill('English');
  await dialog.getByLabel('Artist', { exact: true }).fill('Edited artist');
  await dialog.getByLabel('Album', { exact: true }).fill('Edited album');
  await dialog.getByLabel('Context description').fill('From the video');
  await expect(dialog.getByLabel('Release year')).toHaveCount(0);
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
  await page.getByRole('menuitem', { name: 'Track details' }).click();
  await expect(page.getByRole('dialog', { name: 'Track details' })
    .getByText('Edited artist \u2022 Edited album', { exact: true })).toBeVisible();
  await page.getByRole('button', { name: 'Edit metadata', exact: true }).click();
  await expect(page.getByRole('dialog').getByLabel('Artist', { exact: true })).toHaveValue(
    'Edited artist',
  );
  await expect(page.getByRole('dialog').getByLabel('Title 2', { exact: true })).toHaveValue(
    'Alternative',
  );
  await expect(page.getByRole('dialog').getByLabel('Context description')).toHaveValue(
    'From the video',
  );
});

test('keeps the active player and docked queue in sync after editing a track', async ({ page }) => {
  await page.setViewportSize({ width: 1920, height: 1000 });
  await installTauriFixture(page, { platform: 'windows' });
  await page.goto('/collections');
  const row = page.getByRole('row', { name: 'Play YouTube Fixture', exact: true });
  await row.dblclick();
  const footer = page.locator('footer');
  await expect(footer.getByRole('button', { name: 'Pause', exact: true })).toBeVisible();

  const dock = page.getByRole('complementary', { name: 'Queue', exact: true });
  const search = dock.getByRole('searchbox', { name: 'Search queue' });
  await search.fill('Renamed Track');
  await expect(dock.getByText('YouTube Fixture', { exact: true })).toHaveCount(0);
  await page.getByRole('row', { name: 'Pause YouTube Fixture', exact: true }).click({ button: 'right' });
  await page.getByRole('menuitem', { name: 'Track details' }).click();
  await page.getByRole('button', { name: 'Edit metadata', exact: true }).click();
  const dialog = page.getByRole('dialog', { name: 'Edit Metadata' });
  await dialog.getByLabel('Title', { exact: true }).fill('Renamed Track');
  await dialog.getByLabel('Artist', { exact: true }).fill('New Artist');
  await dialog.getByRole('button', { name: 'Save metadata' }).click();

  await expect(footer.getByRole('heading', { name: /Renamed Track/ })).toBeVisible();
  await expect(footer.getByText('New Artist', { exact: true })).toBeVisible();
  await expect(footer.getByRole('button', { name: 'Pause', exact: true })).toBeVisible();
  await expect(page.getByRole('row', { name: 'Pause Renamed Track', exact: true }).first()).toBeVisible();
  await expect(dock.getByText('Renamed Track', { exact: true })).toBeVisible();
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
  await page.getByRole('menuitem', { name: 'Track details' }).click();
  await page.getByRole('button', { name: 'Edit metadata', exact: true }).click();
  const editor = page.getByRole('dialog');
  await expect(editor.getByLabel('Title', { exact: true })).toHaveValue('Music Source Title');
  await expect(editor.getByLabel('Artist', { exact: true })).toHaveCount(0);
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
  await page.getByRole('row', { name: /My Music Title/ }).click({ button: 'right' });
  await page.getByRole('menuitem', { name: 'Track details' }).click();
  await page.getByRole('button', { name: 'Edit metadata', exact: true }).click();
  await expect(editor.getByLabel('Title', { exact: true })).toHaveValue('My Music Title');
  await expect(editor.getByText('Music Source Title', { exact: true })).toHaveCount(0);
  await editor.getByRole('button', { name: 'Reset metadata' }).click();
  await expect(editor).toBeHidden();
  await expect(page.getByRole('row', { name: /Music Source Title/ })).toBeVisible();
  await expect(player.getByText('Music Source Title', { exact: true })).toBeVisible();
  await page.reload();
  await expect(page.getByRole('row', { name: /Music Source Title/ })).toBeVisible();
});

test('back closes the metadata editor before leaving Collections', async ({ page }) => {
  await installTauriFixture(page);
  await page.goto('/library');
  await page.getByRole('link', { name: 'Collections' }).click();
  await page.getByRole('row', { name: 'Play YouTube Fixture', exact: true }).click({ button: 'right' });
  await page.getByRole('menuitem', { name: 'Track details' }).click();
  const details = page.getByRole('dialog', { name: 'Track details' });
  await expect(details.getByRole('region', { name: 'Playing statistics' })).toBeVisible();
  await details.getByRole('button', { name: 'Edit metadata' }).click();
  const editor = page.getByRole('dialog', { name: 'Edit Metadata' });
  await expect(editor).toBeVisible();
  await page.evaluate(() => history.back());
  await expect(editor).toHaveCount(0);
  await expect(page).toHaveURL(/\/collections$/);
  await page.evaluate(() => history.back());
  await expect(page).toHaveURL(/\/library$/);
});
