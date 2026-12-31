import { test, expect } from '@playwright/test';
import { installTauriFixture } from './tauri';

test('discards playlist editors when Forward switches to another playlist', async ({ page }) => {
  await installTauriFixture(page);
  await page.addInitScript(() => {
    localStorage.setItem('resonance.v1.playlists', JSON.stringify([
      { id: 'first', name: 'First list', tracks: [], pinned: true },
      { id: 'second', name: 'Second list', tracks: [], pinned: true },
    ]));
  });
  await page.goto('/playlists/first');
  const second = page.getByRole('link', { name: 'Second list', exact: true });
  for (const action of ['Rename playlist', 'Customize playlist cover']) {
    await second.click();
    await expect(page).toHaveURL(/playlists\/second$/);
    await page.goBack();
    await expect(page).toHaveURL(/playlists\/first$/);
    await page.getByRole('button', { name: action, exact: true }).click();
    await expect(page.getByRole('dialog')).toBeVisible();
    await page.goForward();
    await expect(page).toHaveURL(/playlists\/second$/);
    await expect(page.getByRole('dialog')).toHaveCount(0);
    await page.goBack();
    await expect(page).toHaveURL(/playlists\/first$/);
  }
});

test('combines rapid playlist cover changes in either order before prior writes finish', async ({ page }) => {
  await installTauriFixture(page);
  await page.addInitScript(() => {
    localStorage.setItem('resonance.v1.playlists', JSON.stringify([
      { id: 'mix', name: 'Mix', tracks: [] },
    ]));
  });
  await page.goto('/playlists/mix');
  await page.getByRole('button', { name: 'Customize playlist cover' }).click();
  const clickTogether = (...labels: string[]) => page.evaluate((names) => {
    for (const name of names)
      document.querySelector<HTMLButtonElement>(`button[aria-label="${name}"]`)!.click();
  }, labels);
  const selected = (name: string) =>
    expect(page.getByRole('button', { name, exact: true })).toHaveAttribute('aria-pressed', 'true');

  await clickTogether('Cover icon heart', 'Cover color #831843');
  await selected('Cover color #831843');
  await selected('Cover icon heart');

  await clickTogether('Cover color #312e81', 'Cover icon moon');
  await selected('Cover icon moon');
  await selected('Cover color #312e81');

  await page.getByRole('button', { name: 'Use track artwork' }).click();
  await expect(page.getByRole('dialog').locator('[aria-pressed="true"]')).toHaveCount(0);
});

test('keeps the creation draft and restores the saved name when playlist writes fail', async ({
  page,
}) => {
  await installTauriFixture(page);
  await page.goto('/playlists');
  await page.evaluate(() => sessionStorage.setItem('fixture:reject-playlist-mutation', 'create'));
  const draft = page.getByRole('textbox', { name: 'Playlist name', exact: true });
  await page.getByRole('button', { name: 'New Playlist', exact: true }).click();
  const create = page.getByRole('button', { name: 'Create playlist', exact: true });
  const playlist = page.getByRole('link', { name: 'Open Retained draft', exact: true });
  await draft.fill('Retained draft');
  await create.click();
  await expect(page.getByText('Fixture playlist write failed', { exact: true })).toBeVisible();
  await expect(draft).toHaveValue('Retained draft');
  await expect(playlist).toHaveCount(0);
  await create.click();
  await expect(draft).toHaveCount(0);
  await playlist.click();

  await page.evaluate(() => sessionStorage.setItem('fixture:reject-playlist-mutation', 'rename'));
  await page.getByRole('button', { name: 'Rename playlist' }).click();
  const rename = page.getByRole('textbox', { name: 'Playlist name', exact: true });
  await rename.fill('Rejected name');
  await page.getByRole('button', { name: 'Save name' }).click();
  await expect(rename).toHaveValue('Retained draft');
});

for (const width of [320, 375, 768, 1024, 1920]) {
  test(`nested playlist picker handles 100 playlists within ${width}px`, async ({ page }) => {
    await page.setViewportSize({ width, height: 667 });
    await installTauriFixture(page);
    await page.addInitScript(
      () =>
        !localStorage.getItem('resonance.v1.playlists') &&
        localStorage.setItem(
          'resonance.v1.playlists',
          JSON.stringify(
            Array.from({ length: 100 }, (_, i) => ({
              id: `p${i}`,
              name: `Playlist ${String(i).padStart(3, '0')}`,
              tracks: [],
            })),
          ),
        ),
    );
    await page.goto('/collections');
    await page.getByRole('button', { name: 'Actions for YouTube Fixture', exact: true }).click();
    const trigger = page.getByRole('menuitem', { name: 'Add to playlist', exact: true });
    if (width < 640) {
      await trigger.hover();
      await expect(page.getByRole('menu', { name: 'Add to playlist', exact: true })).toHaveCount(0);
    }
    await trigger.focus();
    await page.keyboard.press('ArrowRight');
    const picker = page.getByRole('menu', { name: 'Add to playlist', exact: true });
    await expect(page.getByLabel('Search destination playlists')).not.toBeFocused();
    const bounds = await picker.boundingBox();
    expect(bounds!.x).toBeGreaterThanOrEqual(0);
    expect(bounds!.x + bounds!.width).toBeLessThanOrEqual(width);
    expect(bounds!.y + bounds!.height).toBeLessThanOrEqual(667);
    await page.getByLabel('Search destination playlists').fill('099');
    const destination = picker.getByRole('menuitemcheckbox', { name: 'Playlist 099', exact: true });
    await destination.click();
    await expect(destination).toHaveAttribute('aria-checked', 'true');
    await destination.click();
    await expect(destination).toHaveAttribute('aria-checked', 'false');
    await picker.getByRole('button', { name: 'New playlist', exact: true }).click();
    await picker.getByLabel('New playlist name').fill('Fresh');
    await picker.getByRole('button', { name: 'Create playlist and add track' }).click();
    await expect(picker.getByRole('menuitemcheckbox', { name: 'Fresh' })).toHaveAttribute(
      'aria-checked',
      'true',
    );
    await page.keyboard.press('Escape');
    await expect(trigger).toBeFocused();
    await page.keyboard.press('Escape');
    await page.goto('/playlists');
    await page.getByLabel('Search playlists').fill('Fresh');
    await page.getByRole('link', { name: 'Open Fresh', exact: true }).click();
    await expect(
      page.getByRole('row', { name: 'Play YouTube Fixture', exact: true }),
    ).toBeVisible();
    await page.getByRole('button', { name: 'Pin playlist', exact: true }).click();
    await page.getByRole('button', { name: 'Customize playlist cover', exact: true }).click();
    await page.getByRole('button', { name: 'Cover icon heart' }).click();
    await page.getByRole('button', { name: 'Cover color #831843' }).click();
    await page.reload();
    await expect(page.getByRole('button', { name: 'Unpin playlist', exact: true })).toBeVisible();
    await page.getByRole('button', { name: 'Customize playlist cover', exact: true }).click();
    await expect(page.getByRole('button', { name: 'Cover icon heart' })).toHaveAttribute(
      'aria-pressed',
      'true',
    );
  });
}

test('playlist picker follows hover until its trigger is explicitly clicked', async ({ page }) => {
  await page.setViewportSize({ width: 1440, height: 800 });
  await installTauriFixture(page, { platform: 'windows' });
  await page.goto('/collections');
  await page.getByRole('row', { name: 'Play YouTube Fixture' }).click({
    button: 'right',
    position: { x: 200, y: 20 },
  });
  const trigger = page.getByRole('menuitem', { name: 'Add to playlist', exact: true });
  const picker = page.getByRole('menu', { name: 'Add to playlist', exact: true });
  const sibling = page.getByRole('menuitem', { name: 'Queue Next', exact: true });
  await trigger.hover();
  await expect(picker).toBeVisible();
  const bounds = (await picker.boundingBox())!;
  const origin = (await trigger.boundingBox())!;
  const y = origin.y + origin.height / 2;
  await page.mouse.move(bounds.x + 15, y, { steps: 3 });
  await expect(picker.and(page.locator(':hover'))).toBeVisible();
  await page.clock.install();
  await page.clock.fastForward(200);
  await expect(picker).toBeVisible();
  await sibling.hover();
  await expect(picker).toHaveCount(0);

  await trigger.hover();
  await expect(picker).toBeVisible();
  await page.mouse.move(10, 70);
  await expect(picker).toHaveCount(0);

  await trigger.click();
  await expect(page.getByLabel('Search destination playlists')).not.toBeFocused();
  await sibling.hover();
  await page.mouse.move(10, 70);
  await expect(picker).toBeVisible();
  await page.keyboard.press('Escape');
  await expect(picker).toHaveCount(0);
  await expect(trigger).toBeFocused();
});

test('playlist artwork selects the first available cover and can be overridden and reset', async ({
  page,
}) => {
  await installTauriFixture(page);
  await page.addInitScript(() => {
    if (localStorage.getItem('resonance.v1.playlists')) return;
    const tracks = [
      {
        id: 'youtube:bare0000001',
        youtubeId: 'bare0000001',
        title: 'No artwork',
        source: 'youtube',
        filePath: '/music/first.wav',
        duration: 30,
      },
      {
        id: 'youtube:art00000001',
        youtubeId: 'art00000001',
        title: 'Has artwork',
        source: 'youtube',
        filePath: '/music/second.wav',
        duration: 90,
        coverUrl:
          'data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mP8/x8AAwMCAO+j5V8AAAAASUVORK5CYII=',
      },
    ];
    localStorage.setItem(
      'resonance.v1.playlists',
      JSON.stringify([{ id: 'covers', name: 'Covers', tracks }]),
    );
  });
  await page.goto('/playlists');
  const playlist = page.getByRole('group', { name: 'Covers', exact: true });
  await expect(playlist.getByRole('img', { name: 'Has artwork', exact: true })).toBeVisible();
  await expect(playlist).toContainText('2 tracks \u00b7 2:00');
  await playlist.getByRole('button', { name: 'Play Covers', exact: true }).click();
  await expect(page.locator('footer')).toContainText('No artwork');
  await playlist.getByRole('link', { name: 'Open Covers', exact: true }).click();
  await page.getByRole('button', { name: 'Customize playlist cover', exact: true }).click();
  const cover = page.getByRole('button', { name: 'Customize playlist cover', exact: true });
  await page.getByRole('button', { name: 'Cover icon star', exact: true }).click();
  await expect(cover.getByRole('img')).toHaveCount(0);
  await page.getByRole('button', { name: 'Use track artwork', exact: true }).click();
  await expect(cover.getByRole('img', { name: 'Has artwork', exact: true })).toBeVisible();
});
