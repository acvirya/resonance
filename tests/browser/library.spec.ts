import { test, expect } from '@playwright/test';
import { installTauriFixture } from './tauri';
import { switchPlayerMode } from './player-mode';

test('list and player switch a single status icon as a track is saved, downloaded and removed', async ({
  page,
}) => {
  await page.setViewportSize({ width: 320, height: 667 });
  await installTauriFixture(page);
  await page.goto('/explore');
  await page.getByLabel('Search online').fill('fixture');
  await page.getByRole('button', { name: 'Search', exact: true }).click();
  const row = page.getByRole('listitem').filter({
    has: page.getByRole('row', { name: /Online Fixture/ }),
  });
  const footer = page.locator('footer');
  async function checkQueue(label: string | null) {
    await footer.getByRole('button', { name: 'Open full player', exact: true }).click();
    await footer.getByRole('button', { name: 'Toggle Queue', exact: true }).click();
    const queued = page.getByRole('list', { name: 'Playing queue', exact: true });
    await expect(queued.getByRole('img', { name: 'In Collections', exact: true })).toHaveCount(
      label === 'In Collections' ? 1 : 0,
    );
    await expect(queued.getByRole('img', { name: 'Available offline', exact: true })).toHaveCount(
      label === 'Available offline' ? 1 : 0,
    );
    if (label) await expect(queued.getByRole('img', { name: label, exact: true })).toBeInViewport();
    await page.keyboard.press('Escape');
    await expect(page.getByRole('dialog', { name: 'Playing tracks' })).toHaveCount(0);
    await expect(page.getByRole('dialog', { name: 'Now playing' })).toBeVisible();
    await footer.getByRole('button', { name: 'Close full player', exact: true }).click();
    await expect(footer).toHaveCount(1);
    await expect(footer.getByRole('button', { name: 'Open full player' })).toBeVisible();
  }
  await row.getByRole('row').click();
  await expect(footer.getByRole('button', { name: 'Pause', exact: true })).toBeVisible();
  await footer.getByRole('button', { name: 'Pause', exact: true }).click();
  for (const region of [row, footer]) {
    await expect(region.getByRole('img', { name: 'In Collections', exact: true })).toHaveCount(0);
    await expect(region.getByRole('img', { name: 'Available offline', exact: true })).toHaveCount(
      0,
    );
  }
  await row.getByRole('button', { name: 'Actions for Online Fixture', exact: true }).click();
  await page.getByRole('menuitem', { name: 'Add to collections', exact: true }).click();
  for (const region of [row, footer]) {
    const indicator = region.getByRole('img', { name: 'In Collections', exact: true });
    await expect(indicator).toBeInViewport();
    await expect(indicator.locator('svg')).toHaveCount(1);
    await expect(region.getByRole('img', { name: 'Available offline', exact: true })).toHaveCount(
      0,
    );
  }
  await checkQueue('In Collections');
  await row.getByRole('button', { name: 'Actions for Online Fixture', exact: true }).click();
  await page.getByRole('menuitem', { name: 'Download Online Fixture', exact: true }).click();
  await expect(
    page
      .getByRole('row', { name: /Online Fixture/ })
      .locator('..')
      .getByRole('img', { name: 'Available offline', exact: true }),
  ).toBeVisible();
  for (const region of [row, footer]) {
    const indicator = region.getByRole('img', { name: 'Available offline', exact: true });
    await expect(indicator).toBeInViewport();
    await expect(indicator.locator('svg')).toHaveCount(1);
    await expect(region.getByRole('img', { name: 'In Collections', exact: true })).toHaveCount(0);
  }
  await checkQueue('Available offline');
  await row.getByRole('button', { name: 'Actions for Online Fixture', exact: true }).click();
  await expect(
    page.getByRole('menuitem', { name: 'Download Online Fixture', exact: true }),
  ).toBeDisabled();
  await page.keyboard.press('Escape');
  expect(
    await page.evaluate(
      () =>
        (window as unknown as { __calls: { command: string }[] }).__calls.filter(
          (call) => call.command === 'download_track',
        ).length,
    ),
  ).toBe(1);
  await switchPlayerMode(page, 'Mini player');
  await page.setViewportSize({ width: 320, height: 260 });
  await expect(
    footer.getByRole('img', { name: 'Available offline', exact: true }),
  ).toBeInViewport();
  await switchPlayerMode(page, 'Full player');
  await page.setViewportSize({ width: 320, height: 667 });
  await row.getByRole('button', { name: 'Actions for Online Fixture', exact: true }).click();
  await page.getByRole('menuitem', { name: 'Remove from collections', exact: true }).click();
  await page
    .getByRole('alertdialog')
    .getByRole('button', { name: 'Remove from Collections', exact: true })
    .click();
  await expect(page.getByRole('alertdialog')).toHaveCount(0);
  await checkQueue(null);
  for (const region of [row, footer]) {
    await expect(region.getByRole('img', { name: 'In Collections', exact: true })).toHaveCount(0);
    await expect(region.getByRole('img', { name: 'Available offline', exact: true })).toHaveCount(
      0,
    );
  }
});

test('adds without favorite or download, then removes the managed download and retains one identity', async ({
  page,
}) => {
  await installTauriFixture(page);
  await page.goto('/explore');
  await page.getByLabel('Search online').fill('fixture');
  await page.getByRole('button', { name: 'Search', exact: true }).click();
  await page.getByRole('button', { name: 'Actions for Online Fixture', exact: true }).click();
  await expect(page.getByRole('menuitem', { name: 'Edit Metadata' })).toHaveCount(0);
  await page.getByRole('menuitem', { name: 'Add to collections', exact: true }).click();
  await page.goto('/collections');
  const row = page.getByRole('row', { name: 'Play Online Fixture', exact: true });
  await expect(row).toHaveCount(1);
  await expect(
    page.getByRole('button', { name: 'Add Online Fixture to favorites', exact: true }),
  ).toBeVisible();
  await page.getByRole('button', { name: 'Actions for Online Fixture', exact: true }).click();
  await page.getByRole('menuitem', { name: 'Download Online Fixture', exact: true }).click();
  await expect(
    row.locator('..').getByRole('img', { name: 'Available offline', exact: true }),
  ).toBeVisible();
  await page.reload();
  await expect(row).toHaveCount(1);
  await row.click({ button: 'right' });
  await expect(
    page.getByRole('menuitem', { name: 'Download Online Fixture', exact: true }),
  ).toBeDisabled();
  await page.getByRole('menuitem', { name: 'Remove from collections', exact: true }).click();
  await page
    .getByRole('alertdialog')
    .getByRole('button', { name: 'Remove from Collections', exact: true })
    .click();
  await expect(row).toHaveCount(0);
  await page.reload();
  await expect(row).toHaveCount(0);
});

for (const action of ['favorite', 'playlist', 'download']) {
  test(`${action} automatically adds an unsaved track to Library`, async ({ page }) => {
    await installTauriFixture(page);
    await page.addInitScript(() =>
      localStorage.setItem(
        'resonance.v1.playlists',
        JSON.stringify([{ id: 'mix', name: 'Mix', tracks: [] }]),
      ),
    );
    await page.goto('/explore');
    await page.getByLabel('Search online').fill('fixture');
    await page.getByRole('button', { name: 'Search', exact: true }).click();
    await page.getByRole('button', { name: 'Actions for Online Fixture', exact: true }).click();
    await expect(page.getByRole('menuitem', { name: 'Edit Metadata' })).toHaveCount(0);
    if (action === 'playlist') {
      await page.getByRole('menuitem', { name: 'Add to playlist', exact: true }).click();
      await page.getByRole('menuitemcheckbox', { name: 'Mix', exact: true }).click();
      await page.keyboard.press('Escape');
      await page.keyboard.press('Escape');
    } else if (action === 'download') {
      await page.getByRole('menuitem', { name: 'Download Online Fixture', exact: true }).click();
      await expect(
        page
          .getByRole('row', { name: /Online Fixture/ })
          .locator('..')
          .getByRole('img', { name: 'Available offline', exact: true }),
      ).toBeVisible();
    } else {
      await page.keyboard.press('Escape');
      await page
        .getByRole('button', { name: 'Add Online Fixture to favorites', exact: true })
        .click();
      await expect(
        page.getByRole('button', { name: 'Remove Online Fixture from favorites', exact: true }),
      ).toHaveAttribute('aria-pressed', 'true');
      await page
        .getByRole('button', { name: 'Remove Online Fixture from favorites', exact: true })
        .click();
      await expect(
        page.getByRole('button', { name: 'Add Online Fixture to favorites', exact: true }),
      ).toHaveAttribute('aria-pressed', 'false');
    }
    await page.getByRole('button', { name: 'Actions for Online Fixture', exact: true }).click();
    await expect(page.getByRole('menuitem', { name: 'Track details' })).toBeVisible();
    await page.keyboard.press('Escape');
    if (action === 'playlist') {
      await page.goto('/playlists/mix');
      await expect(
        page.getByRole('row', { name: 'Play Online Fixture', exact: true }),
      ).toBeVisible();
      await page.getByRole('button', { name: 'Actions for Online Fixture', exact: true }).click();
      await page.getByRole('menuitem', { name: 'Remove from playlist', exact: true }).click();
      await expect(page.getByRole('row', { name: 'Play Online Fixture', exact: true })).toHaveCount(
        0,
      );
    }
    await page.goto('/collections');
    await expect(page.getByRole('row', { name: 'Play Online Fixture', exact: true })).toHaveCount(
      1,
    );
    await page.reload();
    await expect(page.getByRole('row', { name: 'Play Online Fixture', exact: true })).toHaveCount(
      1,
    );
  });
}

test('confirms removal of favorites, all playlist memberships and offline audio while retaining history', async ({
  page,
}) => {
  await page.setViewportSize({ width: 320, height: 667 });
  await installTauriFixture(page);
  await page.addInitScript(() =>
    localStorage.setItem(
      'resonance.v1.playlists',
      JSON.stringify(['A', 'B'].map((name) => ({ id: name, name, tracks: [] }))),
    ),
  );
  await page.goto('/explore');
  await page.getByLabel('Search online').fill('fixture');
  await page.getByRole('button', { name: 'Search', exact: true }).click();
  await page.getByRole('row', { name: 'Play Online Fixture', exact: true }).click();
  await page.getByRole('row', { name: 'Pause Online Fixture', exact: true }).click();
  await page.getByRole('button', { name: 'Add Online Fixture to favorites', exact: true }).click();
  await page.getByRole('button', { name: 'Actions for Online Fixture', exact: true }).click();
  await page.getByRole('menuitem', { name: 'Download Online Fixture', exact: true }).click();
  await expect(
    page
      .getByRole('row', { name: /Online Fixture/ })
      .locator('..')
      .getByRole('img', { name: 'Available offline', exact: true }),
  ).toBeVisible();
  await page.getByRole('button', { name: 'Actions for Online Fixture', exact: true }).click();
  await page.getByRole('menuitem', { name: 'Add to playlist', exact: true }).click();
  for (const name of ['A', 'B']) {
    const destination = page.getByRole('menuitemcheckbox', { name, exact: true });
    await destination.click();
    await expect(destination).toHaveAttribute('aria-checked', 'true');
  }
  await page.keyboard.press('Escape');
  await page.keyboard.press('Escape');
  await page.getByRole('button', { name: 'Actions for Online Fixture', exact: true }).click();
  await page.getByRole('menuitem', { name: 'Remove from collections', exact: true }).click();
  const dialog = page.getByRole('alertdialog');
  await expect(dialog).toHaveAccessibleDescription(
    /Favorites, and all playlists\. Its downloads,\s*cached audio, saved artwork, and recommendation data/,
  );
  await expect(dialog.getByRole('button', { name: 'Cancel' })).toBeFocused();
  await expect(
    dialog.getByRole('button', { name: 'Remove from Collections', exact: true }),
  ).toBeInViewport();
  await page.keyboard.press('Escape');
  await expect(dialog).toHaveCount(0);
  await expect(
    page.getByRole('button', { name: 'Remove Online Fixture from favorites', exact: true }),
  ).toHaveAttribute('aria-pressed', 'true');
  await page.getByRole('button', { name: 'Actions for Online Fixture', exact: true }).click();
  await page.getByRole('menuitem', { name: 'Remove from collections', exact: true }).click();
  await dialog.getByRole('button', { name: 'Remove from Collections', exact: true }).click();
  await expect(dialog).toHaveCount(0);
  await expect(
    page.getByRole('button', { name: 'Add Online Fixture to favorites', exact: true }),
  ).toHaveAttribute('aria-pressed', 'false');
  await page.getByRole('button', { name: 'Actions for Online Fixture', exact: true }).click();
  await expect(page.getByRole('menuitem', { name: 'Edit Metadata' })).toHaveCount(0);
  await page.keyboard.press('Escape');
  for (const path of ['/collections', '/favorites', '/playlists/A', '/playlists/B']) {
    await page.goto(path);
    await expect(page.getByRole('row', { name: /Online Fixture/ })).toHaveCount(0);
  }
  await page.goto('/recent');
  await expect(page.getByRole('row', { name: 'Resume Online Fixture', exact: true })).toBeVisible();
});

test('creates, renames, restores and deletes a playlist through the UI', async ({ page }) => {
  const errors: string[] = [];
  page.on('pageerror', (error) => errors.push(error.message));
  await page.goto('/playlists');
  await page.locator('main').getByRole('button', { name: 'New Playlist' }).click();
  await page.getByLabel('Playlist name', { exact: true }).fill('Road Trip');
  await page.locator('main').getByRole('button', { name: 'Create playlist' }).click();
  await page.getByRole('link', { name: 'Open Road Trip', exact: true }).click();
  await expect(page.getByRole('button', { name: 'Available offline', exact: true })).toHaveCount(0);
  await page.getByRole('button', { name: 'Rename playlist' }).click();
  await page.getByLabel('Playlist name').fill('Travel');
  await page.getByRole('button', { name: 'Save name' }).click();
  await expect(page.getByRole('heading', { name: 'Travel' })).toBeVisible();
  await page.reload();
  await expect(page.getByRole('heading', { name: 'Travel' })).toBeVisible();
  await page.getByRole('button', { name: 'Playlist actions' }).click();
  await page.getByRole('menuitem', { name: 'Delete playlist' }).click();
  await page.getByRole('link', { name: 'All playlists', exact: true }).click();
  await expect(page.getByText('No playlists yet', { exact: true })).toBeVisible();
  expect(errors).toEqual([]);
});

test('Library searches tracks and playlists together and restores categories on clear', async ({ page }) => {
  await installTauriFixture(page, { trackCount: 3 });
  await page.goto('/playlists');
  await page.getByRole('button', { name: 'New Playlist' }).click();
  await page.getByLabel('Playlist name', {exact:true}).fill('Song mix');
  await page.getByRole('button', { name: 'Create playlist', exact:true }).click();
  await page.getByRole('link', { name: 'Open Song mix' }).waitFor();
  await page.goto('/library');
  await expect(page.getByRole('link', { name: 'Collections' })).toContainText('3 tracks');
  await page.getByRole('searchbox', { name: 'Search library' }).fill('Song');
  await expect(page.getByRole('row', { name: 'Play Song 00000' })).toHaveCount(1);
  await expect(page.getByRole('link', { name: 'Song mix' })).toBeVisible();
  await page.getByRole('button', { name: 'Clear search' }).click();
  await expect(page.getByRole('navigation', { name: 'Library categories' })).toBeVisible();
});
