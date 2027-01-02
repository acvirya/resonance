import { navigate } from './navigation';
import { test, expect } from '@playwright/test';
import { installTauriFixture } from './tauri';

test('Explore recovers usable entries from malformed search history', async ({ page }) => {
  await installTauriFixture(page);
  await page.addInitScript(() => {
    localStorage.setItem('resonance.explore.history', JSON.stringify([
      null, '  Jazz ', 'jazz', 1, 'Jazz', 'Jazz', ' ', 'a'.repeat(501), 'Piano',
    ]));
  });
  await page.goto('/explore');
  const entries = page.getByRole('button', { name: /^Remove search / });
  await expect(entries).toHaveCount(2);
  await expect(entries.first()).toHaveAccessibleName('Remove search Jazz');
  await expect(entries.last()).toHaveAccessibleName('Remove search Piano');
});

test('clearing Explore allows immediately repeating a pending search', async ({ page }) => {
  await installTauriFixture(page);
  await page.goto('/explore');
  const search = page.getByRole('searchbox', { name: 'Search online' });
  await search.fill('paginated tracks');
  await page.evaluate(() => {
    const { __TAURI_INTERNALS__: api } = window as unknown as {
      __TAURI_INTERNALS__: { invoke: (command: string, args: unknown) => Promise<unknown> };
    };
    const invoke = api.invoke;
    api.invoke = async (command, args) => {
      if (command !== 'search_online') return invoke(command, args);
      api.invoke = invoke;
      return new Promise(() => {});
    };
  });
  const submit = page.getByRole('button', { name: 'Search', exact: true });
  await submit.click();
  await expect(submit).toBeDisabled();
  await page.getByRole('button', { name: 'Clear search' }).click();
  await search.fill('paginated tracks');
  await expect(submit).toBeEnabled();
  await submit.click();
  await expect(page.getByRole('row', { name: 'Play First search page' })).toBeVisible();
});

test('opens the same YouTube source from Explore, Now Playing, and the queue', async ({ page }) => {
  await page.setViewportSize({ width: 1024, height: 700 });
  await installTauriFixture(page);
  await page.goto('/explore');
  const search = page.getByRole('searchbox', { name: 'Search online' });
  await search.fill('fixture');
  await search.press('Enter');
  const openSource = async () => {
    const action = page.getByRole('menu').getByRole('menuitem').last();
    await expect(action).toHaveText('Open in YouTube');
    await action.click();
    await expect(page.getByRole('menu')).toHaveCount(0);
  };

  await page.getByRole('button', { name: 'Actions for Online Fixture' }).click();
  await openSource();
  await page.getByRole('row', { name: 'Play Online Fixture' }).click();
  await expect(page.getByRole('row', { name: 'Pause Online Fixture' })).toBeVisible();
  await page.getByRole('button', { name: 'Track actions', exact: true }).click();
  await openSource();
  await page.getByRole('button', { name: 'Toggle Queue' }).click();
  await page
    .getByRole('list', { name: 'Playing queue', exact: true })
    .getByRole('button', { name: 'Play Online Fixture', exact: true })
    .click({ button: 'right' });
  await openSource();

  const calls = await page.evaluate(
    () => (window as unknown as { __calls: { command: string; args: unknown }[] }).__calls,
  );
  const open = { command: 'open_youtube_track', args: { youtubeId: 'abcdefghijk' } };
  expect(calls.filter(({ command }) => command === open.command)).toEqual([open, open, open]);
  await expect(page).toHaveURL(/\/explore(?:\?|$)/);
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
  await page.getByRole('button', { name: 'Load more' }).click();
  await expect(page.getByRole('row', { name: 'Play Second catalogue page' })).toBeVisible();
  await expect(page.getByRole('row', { name: 'Pause Online Fixture' })).toBeVisible();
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
  await expect(page.getByText('No matches yet', { exact: true })).toBeVisible();
  await expect(page.getByRole('button', { name: 'Load more' })).toBeVisible();
  expect(await overflow()).toBe(0);
  await page.goBack();
  await expect(channel).toBeVisible();
});

test('appends artist track matches and restores the search on Back', async ({ page }) => {
  await page.setViewportSize({ width: 320, height: 700 });
  await installTauriFixture(page);
  await page.goto('/explore/artist/UC1234567890123456789012?source=music');
  const search = page.getByRole('searchbox', { name: 'Search artist tracks' });
  const submit = page.getByRole('button', { name: 'Search', exact: true });
  await expect(page.getByRole('row', { name: 'Play Online Fixture' })).toBeVisible();
  await expect(submit.getByText('Search', { exact: true })).toBeHidden();
  await search.fill('nLi');
  await expect(page.getByRole('row', { name: 'Play Online Fixture' })).toBeVisible();
  await search.fill('E');
  await submit.click();
  await expect(page.getByRole('row', { name: 'Play Online Fixture' })).toBeVisible();

  const next = page.getByRole('button', { name: 'Load more' });
  await next.click();
  await expect(page.getByRole('row', { name: 'Play Second catalogue page' })).toBeVisible();
  await expect(page.getByRole('row', { name: 'Play Online Fixture' })).toHaveCount(1);
  await expect(search).toHaveValue('E');
  const calls = await page.evaluate(
    () => (window as unknown as { __calls: { command: string; args: unknown }[] }).__calls,
  );
  expect(calls.filter(({ command }) => command === 'online_artist_tracks')).toHaveLength(2);
  expect(calls).toContainEqual({
    command: 'online_artist_tracks',
    args: {
      channelId: 'UC1234567890123456789012',
      offset: 30,
      source: 'youtubeMusic',
    },
  });
  await page.getByRole('link', { name: 'Back to artists' }).click();
  await expect(page).toHaveURL(/\/explore\?tab=artists$/);
  await page.goBack();
  await expect(page).toHaveURL(/\/explore\/artist\/[^?]+\?source=music&q=/);
  await expect(page.getByRole('row', { name: 'Play Online Fixture' })).toBeVisible();
  await expect(page.getByRole('row', { name: 'Play Second catalogue page' })).toBeVisible();
  expect(await page.locator('main').evaluate((node) => node.scrollWidth - node.clientWidth)).toBe(
    0,
  );
  await page.getByRole('button', { name: 'Clear search' }).click();
  await expect(search).toHaveValue('');
  await expect(page.getByRole('row', { name: 'Play Online Fixture' })).toBeVisible();
  await expect(page).toHaveURL(/\?source=music$/);
});

test('continues an empty artist page and reports a completed empty search', async ({
  page,
}) => {
  await installTauriFixture(page);
  await page.goto('/explore/artist/UC0000000000000000000000');
  const search = page.getByRole('searchbox', { name: 'Search artist tracks' });
  await search.fill('rare cover');
  await search.press('Enter');
  await expect(page.getByText('No matches yet', { exact: true })).toBeVisible();
  await page.getByRole('button', { name: 'Load more' }).click();
  await expect(page.getByRole('row', { name: 'Play Rare Cover' })).toBeVisible();
  await expect(page).toHaveURL(/\?q=rare\+cover$/);
  await search.fill('no tracks');
  await search.press('Enter');
  await expect(page.getByText('No matching tracks', { exact: true })).toBeVisible();
  await expect(page.getByRole('button', { name: 'Load more' })).toHaveCount(0);
});

test('appends tracks at 320px and preserves them across Explore tabs', async ({ page }) => {
  await page.setViewportSize({ width: 320, height: 640 });
  await installTauriFixture(page);
  await page.goto('/explore');
  const search = page.getByRole('searchbox', { name: 'Search online' });
  await search.fill('paginated tracks');
  await search.press('Enter');
  const first = page.getByRole('row', { name: 'Play First search page' });
  const last = page.getByRole('row', { name: 'Play Last search page' });
  await expect(first).toBeVisible();
  await page.getByRole('button', { name: 'Load more' }).click();
  await expect(last).toBeVisible();
  await expect(first).toHaveCount(1);
  await expect(page.getByRole('button', { name: 'Load more' })).toHaveCount(0);
  await page.getByRole('tab', { name: 'Artists' }).click();
  await page.getByRole('tab', { name: 'Tracks' }).click();
  await expect(last).toBeVisible();
  await expect(first).toBeVisible();
  await expect(search).toHaveValue('paginated tracks');
});

test('appends additional artist results and keeps the existing cards', async ({ page }) => {
  await installTauriFixture(page);
  await page.goto('/explore?tab=artists');
  const search = page.getByRole('searchbox', { name: 'Search online' });
  await search.fill('paged artists');
  await search.press('Enter');
  const first = page.getByRole('link', { name: 'Fixture Artist YouTube Music' });
  await expect(first).toBeVisible();
  await page.getByRole('button', { name: 'Load more' }).click();
  await expect(page.getByRole('link', { name: 'Another Artist YouTube Music' })).toBeVisible();
  await expect(first).toHaveCount(1);
  await expect(page.getByRole('button', { name: 'Load more' })).toHaveCount(0);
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
  await page.getByRole('link', { name: 'General' }).click();
  await page.locator('#tools summary').click();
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

test('desktop Subscription News shows duration and opens actions by right click', async ({ page }) => {
  await installTauriFixture(page, { platform: 'windows' });
  await page.goto('/explore/artist/UC1234567890123456789012?source=music');
  await page.getByRole('button', { name: 'Subscribe', exact: true }).click();
  await page.getByRole('link', { name: 'Home', exact: true }).click();
  const news = page.getByRole('region', { name: 'Subscription News' });
  await expect(news).toContainText('0:30');
  await expect(news.getByRole('button', { name: /Actions for/ })).toHaveCount(0);
  const play = news.getByRole('button', { name: 'Play New subscription upload' });
  await play.focus();
  await page.keyboard.press('Tab');
  await page.keyboard.press('Shift+Tab');
  await expect(play).toBeFocused();
  await expect(news.getByRole('listitem').first()).toHaveCSS('outline-style', 'solid');
  await play.click({ button: 'right' });
  await expect(page.getByRole('menuitem', { name: /Open in YouTube/i })).toBeVisible();
});

test('subscribes from an artist page and filters Subscription News from Settings', async ({ page }) => {
  await page.setViewportSize({ width: 320, height: 700 });
  await installTauriFixture(page, { platform: 'android' });
  const artist = '/explore/artist/UC1234567890123456789012?source=music';
  await page.goto(artist);
  await page.getByRole('button', { name: 'Subscribe', exact: true }).click();
  await expect(page.getByRole('button', { name: 'Unsubscribe' })).toBeEnabled();
  await page.evaluate(() => {
    const id = 'UC2222222222222222222222';
    sessionStorage.setItem('subscription:' + id, 'ZZZ Second channel');
    sessionStorage.setItem('subscribed-at:' + id, String(Date.now() + 5000));
  });
  await page.getByRole('link', { name: 'Home', exact: true }).click();
  await expect(page.getByRole('region', { name: 'Subscription News' })).toContainText('New subscription upload');
  await page.getByRole('link', { name: 'Settings', exact: true }).click();
  await page.getByRole('link', { name: 'Subscriptions', exact: true }).click();
  await page.locator('#filters summary').click();
  const minimum = page.getByRole('spinbutton', { name: 'Minimum duration (seconds)' });
  const maximum = page.getByRole('spinbutton', { name: 'Maximum duration (seconds)' });
  await expect(minimum).toHaveValue('60');
  await expect(maximum).toHaveValue('0');
  await maximum.fill('40');
  await expect(page.getByRole('button', { name: 'Save filters' })).toBeDisabled();
  await maximum.fill('140');
  await page.getByRole('button', { name: 'Save filters' }).click();
  await expect(page.getByRole('button', { name: 'Save filters' })).toBeDisabled();
  await page.getByRole('link', { name: 'Home', exact: true }).click();
  await expect(page.getByRole('region', { name: 'Subscription News' })).toContainText('No uploads match');
  await page.getByRole('link', { name: 'Settings', exact: true }).click();
  await page.getByRole('link', { name: 'Subscriptions', exact: true }).click();
  const channels = page.getByRole('list', { name: 'Subscribed channels' }).getByRole('listitem');
  await expect(channels.first()).toContainText('ZZZ Second channel');
  await page.getByRole('button', { name: 'Sort subscribed channels' }).click();
  await page.getByRole('option', { name: 'Name (A–Z)' }).click();
  await expect(channels.last()).toContainText('ZZZ Second channel');
  await channels.first().getByRole('button', { name: /Unsubscribe from/ }).click();
  await expect(channels).toHaveCount(1);
  await page.getByRole('button', { name: 'Unsubscribe from ZZZ Second channel' }).click();
  await expect(page.getByText('You haven’t subscribed to any channels yet.')).toBeVisible();
  await page.getByRole('link', { name: 'Home', exact: true }).click();
  await expect(page.getByRole('region', { name: 'Subscription News' })).toHaveCount(0);
});

test('refreshing subscription news keeps all loaded pages in the latest order', async ({ page }) => {
  await installTauriFixture(page);
  await page.addInitScript(() => {
    sessionStorage.setItem('subscription:UC1234567890123456789012', 'Fixture channel');
    sessionStorage.setItem('subscription:upload-indices', JSON.stringify(
      Array.from({ length: 50 }, (_, index) => index + 1),
    ));
  });
  await page.goto('/');
  const items = page.getByRole('region', { name: 'Subscription News' }).getByRole('listitem');
  await expect(items).toHaveCount(24);
  await page.getByRole('button', { name: 'Load more', exact: true }).click();
  await expect(items).toHaveCount(48);

  await page.evaluate(() => {
    const key = 'subscription:upload-indices';
    const indices = JSON.parse(sessionStorage.getItem(key)!);
    sessionStorage.setItem(key, JSON.stringify([0, ...indices]));
    (window as unknown as { __emitNative(event: string, payload: unknown): void })
      .__emitNative('subscription-news-updated', null);
  });

  await expect(items.first()).toContainText('Subscription upload 0');
  await expect(items).toHaveCount(48);
  await expect(items.last()).toContainText('Subscription upload 47');
});

test('artist subscription status can be retried after a catalogue read fails', async ({ page }) => {
  await installTauriFixture(page);
  await page.goto('/explore?tab=artists');
  const search = page.getByRole('searchbox', { name: 'Search online' });
  await search.fill('fixture artist');
  await search.press('Enter');
  const artist = page.getByRole('link', { name: 'Fixture Artist YouTube Music' });
  await expect(artist).toBeVisible();
  await page.evaluate(() => {
    const { __TAURI_INTERNALS__: api } = window as unknown as {
      __TAURI_INTERNALS__: { invoke: (command: string, args: unknown) => Promise<unknown> };
    };
    const invoke = api.invoke;
    api.invoke = async (command, args) => {
      if (command !== 'subscription_status') return invoke(command, args);
      api.invoke = invoke;
      throw new Error('Catalogue busy');
    };
  });
  await artist.click();
  await page.getByRole('button', { name: 'Retry subscription status' }).click();
  await expect(page.getByRole('button', { name: 'Subscribe', exact: true })).toBeEnabled();
});

test('Explore waits for an in-flight subscription and lets the user retry a failed read', async ({ page }) => {
  await installTauriFixture(page);
  await page.goto('/explore/artist/UC1234567890123456789012?source=music');
  await expect(page.getByRole('button', { name: 'Subscribe', exact: true })).toBeEnabled();
  await page.evaluate(() => {
    const { __TAURI_INTERNALS__: api } = window as unknown as {
      __TAURI_INTERNALS__: { invoke: (command: string, args: unknown) => Promise<unknown> };
    };
    const invoke = api.invoke.bind(api);
    const gate = Promise.withResolvers<void>();
    Object.assign(window, { finishSubscription: gate.resolve });
    let failOnce = true;
    api.invoke = async (command, args) => {
      if (command === 'subscription_set') await gate.promise;
      if (command === 'subscription_channels' && failOnce) {
        failOnce = false;
        throw new Error('Catalogue busy');
      }
      return invoke(command, args);
    };
  });
  await page.getByRole('button', { name: 'Subscribe', exact: true }).click();
  await page.getByRole('link', { name: 'Back to artists' }).click();
  await expect(page.getByRole('searchbox', { name: 'Search online' })).toBeVisible();
  const retry = page.getByRole('button', { name: 'Retry subscriptions' });
  await expect(retry).toHaveCount(0);
  await page.evaluate(() => (window as unknown as { finishSubscription(): void }).finishSubscription());
  await retry.click();
  await expect(page.getByRole('link', { name: /Fixture Artist.*Subscribed/ })).toBeVisible();
  await expect(retry).toHaveCount(0);
});

test('Explore restores recent searches and subscriptions without fetching results on launch', async ({ page }) => {
  await installTauriFixture(page);
  await page.addInitScript(() => {
    sessionStorage.setItem('subscribed-at:UC1234567890123456789012', '123');
    sessionStorage.setItem('subscription:UC1234567890123456789012', 'Fixture Artist');
  });
  await page.goto('/explore');
  await expect(page.getByRole('link', { name: /Fixture Artist.*Subscribed/ })).toBeVisible();
  const search = page.getByRole('searchbox', { name: 'Search online' });
  await search.fill('fixture artist');
  await search.press('Enter');
  await expect(page.getByRole('row', { name: 'Play Online Fixture' })).toBeVisible();
  await page.getByRole('button', { name: 'Clear search' }).click();
  await page.reload();
  await page.getByRole('button', { name: 'fixture artist', exact: true }).click();
  await expect(page.getByRole('row', { name: 'Play Online Fixture' })).toBeVisible();
  await page.getByRole('button', { name: 'Clear search' }).click();
  await page.getByRole('button', { name: 'Remove search fixture artist' }).click();
  await expect(page.getByText('Recent searches')).toHaveCount(0);
});
