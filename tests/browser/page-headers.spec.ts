import { expect, test } from '@playwright/test';
import { installTauriFixture } from './tauri';

for (const width of [320, 375, 768, 1024, 1920]) {
  test(`aligns the tab content and the space below each title at ${width}px`, async ({ page }) => {
    await page.setViewportSize({ width, height: 640 });
    await installTauriFixture(page, { trackCount: 40 });
    const geometry = () =>
      page
        .getByRole('main')
        .locator('.page-content > header')
        .evaluate((header) => {
          const content = header.children.item(1) ?? header.nextElementSibling!;
          const title = header.querySelector('h2')!.getBoundingClientRect();
          const frame = header.getBoundingClientRect();
          const first = content.getBoundingClientRect();
          return {
            left: frame.left,
            right: frame.right,
            titleTop: title.top,
            gap: first.top - title.bottom,
            contentLeft: first.left,
            contentRight: first.right,
          };
        });
    await page.goto('/');
    await expect(page.getByRole('heading', { name: 'Home', exact: true })).toBeVisible();
    const home = await geometry();

    for (const [path, title] of [
      ['/explore', 'Explore'],
      ['/library', 'Library'],
      ['/recent', 'Recents'],
      ['/collections', 'Collections'],
      ['/favorites', 'Favorites'],
      ['/downloads', 'Downloads'],
      ['/settings', 'Settings'],
      ['/playlists', 'Playlists'],
    ]) {
      await page.goto(path);
      await expect(page.getByRole('heading', { name: title, exact: true })).toBeVisible();
      expect(await geometry(), path).toEqual(home);
    }

    await page.getByRole('button', { name: 'New Playlist' }).click();
    await page.getByRole('textbox', { name: 'Playlist name' }).fill('Alignment check');
    await page.getByRole('button', { name: 'Create playlist' }).click();
    await page.getByRole('link', { name: 'Open Alignment check' }).click();
    await expect(page.getByRole('heading', { name: 'Alignment check', exact: true })).toBeVisible();
    expect(await geometry(), 'playlist detail').toEqual(home);
    const actions = page.getByRole('button', { name: 'Pin playlist', exact: true });
    await expect(actions).toBeInViewport({ ratio: 1 });
    expect((await actions.boundingBox())!.x + (await actions.boundingBox())!.width).toBeLessThanOrEqual(home.right);
    await expect(page.getByRole('textbox', { name: 'Playlist name' })).toHaveCount(0);
  });

  test(`keeps the collection controls and columns visible while scrolling at ${width}px`, async ({
    page,
  }) => {
    await page.setViewportSize({ width, height: 640 });
    await installTauriFixture(page, { trackCount: 220 });
    await page.goto('/collections');
    const main = page.getByRole('main');
    const heading = main.getByRole('heading', { name: 'Collections', exact: true });
    const search = main.getByRole('searchbox', { name: 'Search tracks' });
    const columns = main.getByRole('group', { name: 'Track columns' });
    const list = main.getByRole('list', { name: 'Track list' });
    const first = list.getByRole('row', { name: 'Play Song 00000', exact: true });
    await expect(first).toBeVisible();
    await expect(main.getByText('Your collection', { exact: true })).toHaveCount(0);
    await expect(main.getByText('220 tracks found in collection')).toHaveCount(0);
    if (width < 1024) {
      await expect(columns.getByRole('combobox', { name: 'Sort tracks by' })).toHaveValue('added');
    } else {
      await expect(columns.getByRole('button', { name: /Date added, sorted/ })).toBeVisible();
      await expect(columns.getByRole('button', { name: 'Sort by Artist' })).toBeVisible();
      await expect(columns.getByRole('button', { name: 'Sort by Album' })).toBeVisible();
      await expect(columns.getByRole('button', { name: 'Sort by Duration' })).toBeVisible();
    }

    const headingY = (await heading.boundingBox())!.y;
    const searchY = (await search.boundingBox())!.y;
    await first.focus();
    await page.keyboard.press('End');
    const last = list.getByRole('row', { name: 'Play Song 00219', exact: true });
    await expect(last).toBeFocused();
    await expect(last).toBeInViewport({ ratio: 1 });
    await expect(first).toHaveCount(0);
    await expect(heading).toBeInViewport({ ratio: 1 });
    await expect(search).toBeInViewport({ ratio: 1 });
    await expect(columns).toBeInViewport({ ratio: 1 });
    expect((await heading.boundingBox())!.y).toBeCloseTo(headingY);
    expect((await search.boundingBox())!.y).toBeCloseTo(searchY);
    const columnBox = (await columns.boundingBox())!;
    const searchBox = (await search.boundingBox())!;
    expect(columnBox.y).toBeGreaterThanOrEqual(searchBox.y + searchBox.height);

    await page.keyboard.press('PageUp');
    const focused = list.locator('[data-row-focus]:focus');
    await expect(focused).toHaveCount(1);
    await expect(last).not.toBeFocused();
    expect((await focused.boundingBox())!.y).toBeGreaterThanOrEqual(
      columnBox.y + columnBox.height - 1,
    );
  });

  test(`keeps the Explore submit beside the input at ${width}px`, async ({ page }) => {
    await page.setViewportSize({ width, height: 640 });
    await installTauriFixture(page);
    await page.goto('/explore');
    const input = page.getByRole('searchbox', { name: 'Search online' });
    const submit = page.getByRole('button', { name: 'Search', exact: true });
    await input.fill('night drive');
    await expect(submit).toBeEnabled();
    const inputBox = (await input.boundingBox())!;
    const submitBox = (await submit.boundingBox())!;
    expect(submitBox.x).toBeGreaterThan(inputBox.x + inputBox.width);
    expect(Math.abs(submitBox.y - inputBox.y)).toBeLessThanOrEqual(2);
    if (width < 640) await expect(submit.getByText('Search')).toBeHidden();
    else await expect(submit.getByText('Search')).toBeVisible();
    await submit.click();
    const columns = page.getByRole('group', { name: 'Track columns' });
    await expect(columns).toBeVisible();
    expect((await columns.boundingBox())!.height).toBe(32);
  });
}

test('keeps stacked headers flush and rows directly below the columns across track views', async ({
  page,
}) => {
  await page.setViewportSize({ width: 1024, height: 640 });
  await installTauriFixture(page, { trackCount: 50, remoteCount: 40 });
  const channel = 'UC1234567890123456789012';
  await page.goto('/collections');
  await page.evaluate(() => {
    const tracks = Array.from({ length: 50 }, (_, i) => ({
      id: `youtube:${String(i).padStart(11, '0')}`,
      youtubeId: String(i).padStart(11, '0'),
      title: `Song ${String(i).padStart(5, '0')}`,
      source: 'youtube',
      duration: 30,
      inLibrary: true,
      isFavorite: true,
      recent: i + 1,
      downloaded: true,
    }));
    localStorage.setItem(
      '__native_fixture',
      JSON.stringify({
        migrated: true,
        records: Object.fromEntries(tracks.map((track) => [track.id, track])),
        playlists: [{ id: 'compact', name: 'Compact', tracks }],
      }),
    );
  });
  for (const path of [
    '/collections',
    '/favorites',
    '/recent',
    '/downloads',
    '/playlists/compact',
    '/explore',
    `/explore/artist/${channel}?source=music`,
  ]) {
    await page.goto(path);
    if (path === '/explore') {
      await page.getByRole('searchbox', { name: 'Search online' }).fill('song');
      await page.getByRole('button', { name: 'Search', exact: true }).click();
    }
    const columns = page.getByRole('group', { name: 'Track columns' });
    await expect(columns, path).toBeVisible();
    await page.addStyleTag({ content: '.page-header { padding-bottom: 11.5px !important }' });
    const main = page.getByRole('main');
    expect((await columns.boundingBox())!.height, path).toBe(32);
    const initial = await columns.evaluate((header) => {
      const list = document.querySelector('[aria-label="Track list"]')!;
      return list.getBoundingClientRect().top - header.getBoundingClientRect().bottom;
    });
    expect(initial, path).toBeGreaterThanOrEqual(0);
    expect(initial, path).toBeLessThanOrEqual(1); // Only the column divider separates the rows.
    const scrolled = await main.evaluate((element) => {
      element.scrollTop = 660;
      return element.scrollTop;
    });
    expect(scrolled, path).toBeGreaterThan(0);
    await expect
      .poll(
        () =>
          columns.evaluate((element) => {
            const header = document.querySelector('.page-header')!;
            const table = element.closest('.track-table-header')!;
            return Math.abs(
              header.getBoundingClientRect().bottom - table.getBoundingClientRect().top,
            );
          }),
        { message: path },
      )
      .toBeLessThanOrEqual(0.5);
  }
});

test('Downloaded keeps search above the columns and preserves text selection during track selection', async ({
  page,
}) => {
  await page.setViewportSize({ width: 375, height: 640 });
  await installTauriFixture(page, { trackCount: 40 });
  await page.goto('/collections');
  await expect(page.getByRole('row', { name: 'Play Song 00000', exact: true })).toBeVisible();
  await page.evaluate(() => {
    const records = Object.fromEntries(
      Array.from({ length: 40 }, (_, i) => [
        `youtube:${String(i).padStart(11, '0')}`,
        { downloaded: true },
      ]),
    );
    localStorage.setItem(
      '__native_fixture',
      JSON.stringify({ migrated: true, records, playlists: [] }),
    );
  });
  await page.addInitScript(() => {
    sessionStorage.setItem(
      'resonance.navigation.v1',
      JSON.stringify([['collection:downloaded', { search: 'Song' }]]),
    );
  });
  await page.goto('/downloads');
  const search = page.getByRole('searchbox', { name: 'Search downloaded tracks' });
  const chips = page.getByRole('tablist', { name: 'Downloads views' });
  const columns = page.getByRole('group', { name: 'Track columns' });
  await expect(search).toHaveValue('Song');
  await expect(columns.getByRole('combobox')).toHaveValue('added');
  await expect(columns.getByRole('combobox')).toContainText('Date downloaded');
  await page.getByRole('row', { name: 'Play Song 00000', exact: true }).focus();
  await page.keyboard.press('End');
  await expect(page.getByRole('row', { name: 'Play Song 00039', exact: true })).toBeFocused();
  await expect(chips).toBeInViewport({ ratio: 1 });
  await expect(search).toBeInViewport({ ratio: 1 });
  await expect(columns).toBeInViewport({ ratio: 1 });
  const chipsBox = (await chips.boundingBox())!;
  const searchBox = (await search.boundingBox())!;
  expect(searchBox.y).toBeGreaterThanOrEqual(chipsBox.y + chipsBox.height + 12);
  expect((await columns.boundingBox())!.y).toBeGreaterThanOrEqual(
    searchBox.y + searchBox.height + 8,
  );

  await page.getByRole('button', { name: 'Actions for Song 00039', exact: true }).click();
  await page.getByRole('menuitem', { name: 'Select track', exact: true }).click();
  await search.press('ControlOrMeta+a');
  expect(
    await search.evaluate((input: HTMLInputElement) => [input.selectionStart, input.selectionEnd]),
  ).toEqual([0, 4]);
  await expect(page.getByText('1 selected', { exact: true })).toBeVisible();
});
