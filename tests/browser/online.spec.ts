import { navigate } from './navigation';
import { test, expect } from '@playwright/test';
import { installTauriFixture } from './tauri';

test('plays, seeks, and pauses a direct Bilibili video from Explore without saving it', async ({
  page,
}) => {
  await installTauriFixture(page);
  await page.goto('/explore?tab=artists');
  const query = 'https://www.bilibili.com/en/video/BV1b4KPeYE5J/';
  const search = page.getByRole('searchbox', { name: 'Search online' });
  await search.fill(query);
  await search.press('Enter');
  const preview = page.getByRole('region', { name: 'Bilibili preview' });
  const play = preview.getByRole('button', { name: 'Play Bilibili fixture' });
  await expect(play).toBeVisible();
  await expect(page.getByRole('navigation', { name: 'Track search pages' })).toHaveCount(0);
  await play.click();
  const pause = preview.getByRole('button', { name: 'Pause Bilibili fixture' });
  await expect(pause).toBeVisible();
  const footer = page.locator('footer');
  await expect(footer.getByText('Bilibili fixture')).toBeVisible();
  await expect(footer.getByRole('button', { name: 'Add to favorites' })).toHaveCount(0);
  await expect(footer.getByRole('button', { name: 'Track actions' })).toHaveCount(0);
  const progress = footer.getByRole('slider', { name: 'Track progress' });
  await progress.fill('12');
  await progress.dispatchEvent('change');
  await expect.poll(async () => Number(await progress.inputValue())).toBeGreaterThanOrEqual(12);
  await pause.click();
  await expect(play).toBeVisible();
  const calls = await page.evaluate(
    () => (window as unknown as { __calls: { command: string; args: unknown }[] }).__calls,
  );
  expect(calls).toContainEqual({ command: 'search_online', args: { query } });
  expect(calls).toContainEqual({
    command: 'resolve_bilibili_stream',
    args: { videoId: 'BV1b4KPeYE5J' },
  });
  expect(calls.map(({ command }) => command)).not.toContain('resolve_stream');
  expect(calls.map(({ command }) => command)).not.toContain('search_online_artists');
  expect(calls.map(({ command }) => command)).not.toContain('online_metadata');
  expect(calls.map(({ command }) => command)).not.toContain('library_action');
});

test('shows the Bilibili response and offers to retry a refused preview lookup', async ({
  page,
}) => {
  await installTauriFixture(page);
  await page.goto('/explore');
  const search = page.getByRole('searchbox', { name: 'Search online' });
  await search.fill('https://www.bilibili.com/video/BV13x41117TL/');
  await search.press('Enter');
  await expect(
    page
      .getByRole('region', { name: 'Bilibili preview' })
      .getByText('Bilibili refused the request (HTTP 412)', { exact: false }),
  ).toBeVisible();
  await expect(page.getByRole('button', { name: 'Retry' })).toBeVisible();
});

test('switches Explore results, opens an artist catalogue, and returns to the same search', async ({
  page,
}) => {
  await installTauriFixture(page);
  await page.goto('/explore');
  const search = page.getByRole('searchbox', { name: 'Search online' });
  const tabs = page.getByRole('tablist', { name: 'Explore results' });
  const tracks = tabs.getByRole('tab', { name: 'Tracks' });
  const artists = tabs.getByRole('tab', { name: 'Artists' });
  await expect(tabs.getByRole('tab')).toHaveCount(2);
  await expect(tracks).toHaveAttribute('aria-selected', 'true');
  await search.fill('fixture artist');
  await search.press('Enter');
  await expect(page.getByRole('row', { name: 'Play Online Fixture' })).toBeVisible();
  await tracks.focus();
  await tracks.press('ArrowRight');
  await expect(artists).toBeFocused();
  await expect(artists).toHaveAttribute('aria-selected', 'true');
  await page.getByRole('link', { name: 'Fixture Artist YouTube Music' }).click();
  await expect(page.getByRole('heading', { name: 'Fixture Artist' })).toBeVisible();
  await page.getByRole('row', { name: 'Play Online Fixture' }).click();
  await expect(page.getByRole('row', { name: 'Pause Online Fixture' })).toBeVisible();
  await page.getByRole('link', { name: 'Next' }).click();
  await expect(page.getByRole('row', { name: 'Play Second catalogue page' })).toBeVisible();
  await expect(page.getByRole('link', { name: 'Previous' })).toBeVisible();
  await page.getByRole('link', { name: 'Back to artists' }).click();
  await expect(search).toHaveValue('fixture artist');
  await expect(artists).toHaveAttribute('aria-selected', 'true');
  await expect(page.getByRole('link', { name: 'Fixture Artist YouTube Music' })).toBeVisible();
  await tracks.click();
  await expect(page.getByRole('row', { name: 'Pause Online Fixture' })).toBeVisible();
  const calls = await page.evaluate(
    () => (window as unknown as { __calls: { command: string; args: unknown }[] }).__calls,
  );
  expect(calls.filter(({ command }) => command === 'search_online_artists')).toEqual([
    { command: 'search_online_artists', args: { query: 'fixture artist' } },
  ]);
  expect(calls.filter(({ command }) => command === 'online_artist_tracks')).toContainEqual({
    command: 'online_artist_tracks',
    args: { channelId: 'UC1234567890123456789012', offset: 30, source: 'youtubeMusic' },
  });
});

test('opens Artists directly and keeps the search and catalogue within a 320px viewport', async ({
  page,
}) => {
  await page.setViewportSize({ width: 320, height: 700 });
  await installTauriFixture(page);
  await page.goto('/explore?tab=artists');
  const search = page.getByLabel('Search online');
  await search.fill('offline');
  await search.press('Enter');
  await expect(page.getByRole('alert')).toContainText('Artist catalogue network unavailable');
  await expect(page.getByRole('button', { name: 'Retry' })).toBeVisible();
  await search.fill('fixture channel');
  await search.press('Enter');
  const artist = page.getByRole('link', { name: 'Fixture Artist YouTube Music' });
  const channel = page.getByRole('link', { name: 'Fixture Channel YouTube' });
  await expect(channel).toBeVisible();
  const main = page.locator('main');
  const overflow = () => main.evaluate((element) => element.scrollWidth - element.clientWidth);
  expect(await overflow()).toBe(0);
  await artist.click();
  await expect(page.getByRole('row', { name: 'Play Online Fixture' })).toBeVisible();
  expect(await overflow()).toBe(0);
  await page.goBack();
  await expect(channel).toBeVisible();
  await channel.click();
  await expect(page.getByText('No videos', { exact: true })).toBeVisible();
  expect(await overflow()).toBe(0);
  await page.goBack();
  await expect(channel).toBeVisible();
});

test('searches the open artist and preserves the keyword across pages and Back', async ({
  page,
}) => {
  await page.setViewportSize({ width: 320, height: 700 });
  await installTauriFixture(page);
  await page.goto('/explore/artist/UC1234567890123456789012?source=music');
  const search = page.getByRole('searchbox', { name: 'Search artist tracks' });
  const submit = page.getByRole('button', { name: 'Search', exact: true });
  await expect(page.getByRole('row', { name: 'Play Online Fixture' })).toBeVisible();
  await expect(submit.getByText('Search', { exact: true })).toBeHidden();
  await search.fill('唱 & Live?');
  await submit.click();
  await expect(page.getByRole('row', { name: 'Play First matching upload' })).toBeVisible();
  await expect(page.getByRole('row', { name: 'Play Online Fixture' })).toHaveCount(0);
  const next = page
    .getByRole('navigation', { name: 'Artist search pages' })
    .getByRole('link', { name: 'Next' });
  await next.click();
  await expect(page.getByRole('row', { name: 'Play Older matching upload' })).toBeVisible();
  await expect(page.getByRole('row', { name: 'Play First matching upload' })).toHaveCount(0);
  await expect(search).toHaveValue('唱 & Live?');
  const calls = await page.evaluate(
    () => (window as unknown as { __calls: { command: string; args: unknown }[] }).__calls,
  );
  expect(calls).toContainEqual({
    command: 'online_artist_tracks',
    args: {
      channelId: 'UC1234567890123456789012',
      offset: 30,
      source: 'youtubeMusic',
      query: '唱 & Live?',
      searchMode: 'youtube',
    },
  });
  await page.goBack();
  await expect(page.getByRole('row', { name: 'Play First matching upload' })).toBeVisible();
  expect(await page.locator('main').evaluate((node) => node.scrollWidth - node.clientWidth)).toBe(
    0,
  );
  await page.getByRole('button', { name: 'Clear search' }).click();
  await expect(search).toHaveValue('');
  await expect(page.getByRole('row', { name: 'Play Online Fixture' })).toBeVisible();
  await expect(page).toHaveURL(/\?source=music$/);
});

test('continues an empty backup search page and reports a completed empty search', async ({
  page,
}) => {
  await installTauriFixture(page);
  await page.goto('/explore/artist/UC0000000000000000000000');
  const search = page.getByRole('searchbox', { name: 'Search artist tracks' });
  await search.fill('rare cover');
  await search.press('Enter');
  await expect(page.getByText('No matches on this page', { exact: true })).toBeVisible();
  await page.getByRole('link', { name: 'Continue searching' }).click();
  await expect(page.getByRole('row', { name: 'Play Older matching upload' })).toBeVisible();
  await expect(page).toHaveURL(/mode=newpipe&offset=30$/);
  await search.fill('no tracks');
  await search.press('Enter');
  await expect(page.getByText('No matching tracks', { exact: true })).toBeVisible();
  await expect(page.getByRole('navigation', { name: 'Artist search pages' })).toHaveCount(0);
});

test('paginates track search at 320px and keeps the current page across Explore tabs', async ({
  page,
}) => {
  await page.setViewportSize({ width: 320, height: 640 });
  await installTauriFixture(page);
  await page.goto('/explore');
  const search = page.getByRole('searchbox', { name: 'Search online' });
  await search.fill('paginated tracks');
  await search.press('Enter');
  await expect(page.getByRole('row', { name: 'Play First search page' })).toBeVisible();
  const nav = page.getByRole('navigation', { name: 'Track search pages' });
  await expect(nav.getByRole('button', { name: 'Previous' })).toHaveCount(0);
  await nav.getByRole('button', { name: 'Next' }).click();
  await expect(page.getByRole('row', { name: 'Play Last search page' })).toBeVisible();
  await expect(page.getByRole('row', { name: 'Play First search page' })).toHaveCount(0);
  await expect(nav.getByRole('button', { name: 'Next' })).toHaveCount(0);
  await page.getByRole('tab', { name: 'Artists' }).click();
  await expect(nav).toHaveCount(0);
  await page.getByRole('tab', { name: 'Tracks' }).click();
  await expect(page.getByRole('row', { name: 'Play Last search page' })).toBeVisible();
  await nav.getByRole('button', { name: 'Previous' }).click();
  await expect(page.getByRole('row', { name: 'Play First search page' })).toBeVisible();
  await expect(search).toHaveValue('paginated tracks');
});

test('searches Music, plays real browser audio, favorites and downloads into the library', async ({
  page,
}) => {
  await installTauriFixture(page);
  await page.goto('/explore');
  await page.getByLabel('Search online').fill('fixture');
  await expect(page.getByRole('checkbox')).toHaveCount(0);
  await page.getByRole('button', { name: 'Search', exact: true }).click();
  await page.getByRole('row', { name: 'Play Online Fixture', exact: true }).click();
  await expect(page.getByRole('row', { name: 'Pause Online Fixture' })).toBeVisible();
  await page.getByRole('row', { name: 'Pause Online Fixture' }).click();
  await expect(page.getByRole('row', { name: 'Resume Online Fixture' })).toBeVisible();
  await page.getByRole('button', { name: 'Add Online Fixture to favorites', exact: true }).click();
  await page.getByRole('button', { name: 'Actions for Online Fixture', exact: true }).click();
  await page.getByRole('menuitem', { name: 'Download Online Fixture', exact: true }).click();
  await page.getByRole('link', { name: 'Library', exact: true }).click();
  await page.getByRole('link', { name: 'Downloads', exact: true }).click();
  await page.getByRole('tab', { name: 'Download History', exact: true }).click();
  await expect(page.getByRole('list', { name: 'Download jobs', exact: true })).toContainText(
    'completed',
  );
  await expect(page.getByRole('list', { name: 'Download jobs', exact: true })).not.toContainText(
    '/private/',
  );
  const calls = await page.evaluate(
    () =>
      (window as unknown as { __calls: { command: string; args: Record<string, unknown> }[] })
        .__calls,
  );
  expect(calls).toContainEqual({
    command: 'search_online',
    args: { query: 'fixture' },
  });
  await navigate(page, 'Collections');
  await expect(page.getByRole('row', { name: 'Resume Online Fixture', exact: true })).toHaveCount(
    1,
  );
  await page.reload();
  await navigate(page, 'Favorites');
  await expect(page.getByRole('row', { name: 'Resume Online Fixture', exact: true })).toBeVisible();
});

test('surfaces online failures and tool diagnostics and permits retry', async ({ page }) => {
  await installTauriFixture(page);
  await page.goto('/explore');
  await page.getByLabel('Search online').fill('offline');
  await page.getByRole('button', { name: 'Search', exact: true }).click();
  await expect(page.getByRole('alert')).toContainText('Network unavailable');
  await page.getByLabel('Search online').fill('retry');
  await page.getByRole('button', { name: 'Search', exact: true }).click();
  await expect(page.getByRole('row', { name: 'Play Online Fixture' })).toBeVisible();
  await page.getByRole('link', { name: 'Settings', exact: true }).click();
  await page.getByRole('button', { name: 'Check online tools' }).click();
  await expect(page.getByText('fixture-version', { exact: false })).toBeVisible();
  await expect(page.getByText('FFmpeg missing', { exact: false })).toBeVisible();
});

test('automatically recovers from denied audio and enriches the player from Music', async ({
  page,
}) => {
  await installTauriFixture(page, { failPrimaryStream: true, metadataTitle: 'Exact Music Title' });
  await page.goto('/explore');
  await page.getByLabel('Search online').fill('fixture');
  await page.getByRole('button', { name: 'Search', exact: true }).click();
  await page.getByRole('row', { name: 'Play Exact Music Title', exact: true }).click();
  await expect(page.getByRole('row', { name: 'Pause Exact Music Title' })).toBeVisible();
  await expect(
    page.locator('footer').getByText('Exact Music Title', { exact: true }),
  ).toBeVisible();
  const calls = await page.evaluate(
    () =>
      (window as unknown as { __calls: { command: string; args: Record<string, unknown> }[] })
        .__calls,
  );
  expect(calls.filter(({ command }) => command === 'resolve_stream')).toEqual([
    { command: 'resolve_stream', args: { youtubeId: 'abcdefghijk' } },
    { command: 'resolve_stream', args: { youtubeId: 'abcdefghijk', excludedProvider: 'yt-dlp' } },
  ]);
});

test('audio preparation uses the play button spinner without inserting a page banner', async ({
  page,
}) => {
  await installTauriFixture(page, { playbackDelay: 1500 });
  await page.goto('/collections');
  await page.getByRole('row', { name: 'Play YouTube Fixture', exact: true }).click();
  const preparing = page
    .locator('footer')
    .getByRole('button', { name: 'Preparing audio', exact: true });
  await expect(preparing).toHaveAttribute('aria-busy', 'true');
  await expect(page.locator('main')).not.toContainText('Preparing audio');
  await expect(
    page.locator('footer').getByRole('button', { name: 'Pause', exact: true }),
  ).toBeVisible();
});
