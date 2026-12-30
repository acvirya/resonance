import { test, expect, type Page } from '@playwright/test';
import { installTauriFixture } from './tauri';

async function selectFirstTrack(page: Page) {
  await page.getByRole('button', { name: 'Actions for Song 00000', exact: true }).click();
  await page.getByRole('menuitem', { name: 'Select track', exact: true }).click();
}

function trackRow(page: Page, index: number) {
  return page.getByRole('row', {
    name: `Play Song ${String(index).padStart(5, '0')}`,
    exact: true,
  });
}

test('adding selected artist tracks updates every badge on the same page', async ({ page }) => {
  await installTauriFixture(page, { remoteCount: 3 });
  await page.goto('/explore/artist/UC1234567890123456789012?source=music');
  const list = page.getByRole('list', { name: 'Track list', exact: true });
  const collected = list.getByRole('img', { name: 'In Collections', exact: true });
  await expect(trackRow(page, 2)).toBeVisible();
  await expect(collected).toHaveCount(0);

  await selectFirstTrack(page);
  await page.getByRole('button', { name: 'Select All', exact: true }).click();
  await page.getByLabel('Actions for selected tracks').click();
  await page.getByRole('menuitem', { name: 'Add selected to Collections', exact: true }).click();

  await expect(collected).toHaveCount(3, { timeout: 5000 });
  await expect(page).toHaveURL(/\/explore\/artist\/UC1234567890123456789012\?source=music$/);
});

test('batch downloads update badges and selection actions without leaving Explore', async ({
  page,
}) => {
  await installTauriFixture(page, { remoteCount: 2, holdDownloads: true });
  await page.goto('/explore');
  await page.getByLabel('Search online').fill('fixture');
  await page.getByRole('button', { name: 'Search', exact: true }).click();
  await selectFirstTrack(page);
  await page.getByRole('button', { name: 'Select All', exact: true }).click();
  const selectionMenu = page.getByLabel('Actions for selected tracks');
  await selectionMenu.click();
  const download = page.getByRole('menuitem', { name: 'Download selected', exact: true });
  const deleteDownloads = page.getByRole('menuitem', {
    name: 'Delete selected downloads',
    exact: true,
  });
  await download.click();
  const list = page.getByRole('list', { name: 'Track list', exact: true });
  const collected = list.getByRole('img', { name: 'In Collections', exact: true });
  const offline = list.getByRole('img', { name: 'Available offline', exact: true });
  const activeJobs = () =>
    page.evaluate(() => {
      const fixture = window as unknown as {
        __calls: { command: string; args: { jobId: string } }[];
      };
      return fixture.__calls
        .filter(({ command }) => command === 'download_track')
        .map(({ args }) => args.jobId);
    });
  await expect.poll(async () => (await activeJobs()).length).toBe(1);
  await expect(collected).toHaveCount(2);
  await expect(offline).toHaveCount(0);
  const [firstJob] = await activeJobs();
  const finish = (id?: string) =>
    page.evaluate((jobId) => {
      const fixture = window as unknown as { __finishFixtureDownloads: (id?: string) => void };
      fixture.__finishFixtureDownloads(jobId);
    }, id);
  await finish(firstJob);
  await expect(offline).toHaveCount(1);
  await expect(collected).toHaveCount(1);
  await selectionMenu.click();
  await expect(download).toBeEnabled();
  await expect(deleteDownloads).toBeEnabled();

  await expect.poll(async () => (await activeJobs()).length).toBe(2);
  const [, secondJob] = await activeJobs();
  await finish(secondJob);
  await expect(offline).toHaveCount(2);
  await expect(download).toBeDisabled({ timeout: 5000 });
  await deleteDownloads.click();
  await expect(collected).toHaveCount(2);
  await expect(offline).toHaveCount(0);
});

async function trackPoint(page: Page, index: number) {
  const row = trackRow(page, index);
  await expect(row).toBeInViewport({ ratio: 1 });
  const box = (await row.boundingBox())!;
  return { x: box.x + 80, y: box.y + box.height / 2 };
}

test('Ctrl and Shift select a bounded page, queue the selection once and undo it once', async ({
  page,
}) => {
  await installTauriFixture(page, { trackCount: 12 });
  await page.goto('/collections');
  const row = (n: number) =>
    page.getByRole('row', { name: `Play Song ${String(n).padStart(5, '0')}`, exact: true });
  await row(1).click({ modifiers: ['Control'] });
  await row(4).click({ modifiers: ['Shift'] });
  await expect(page.getByText('4 selected', { exact: true })).toBeVisible();
  await expect(row(2)).toHaveAttribute('aria-selected', 'true');
  await expect(page.getByLabel('Pause')).toHaveCount(0);
  await page.getByLabel('Actions for selected tracks').click();
  await page.getByRole('menuitem', { name: 'Queue selected last', exact: true }).click();
  await page.getByLabel('Toggle Queue').click();
  await expect(page.getByRole('list', { name: 'Playing queue' }).getByRole('listitem')).toHaveCount(
    4,
  );
  await page.keyboard.press('Escape');
  await page.getByRole('button', { name: 'Resonance menu' }).click();
  await page.getByRole('menuitem', { name: /Undo Add playlist to queue/ }).click();
  await page.getByLabel('Toggle Queue').click();
  await expect(page.getByText('The queue is empty.', { exact: false })).toBeVisible();
});

test('batch deletion explains impact, cancels safely and uses one native command', async ({
  page,
}) => {
  await installTauriFixture(page, { trackCount: 5 });
  await page.goto('/collections');
  await selectFirstTrack(page);
  await page.getByRole('button', { name: 'Select All', exact: true }).click();
  await page.getByLabel('Actions for selected tracks').click();
  await page
    .getByRole('menuitem', { name: 'Remove selected from Collections', exact: true })
    .click();
  const confirmation = page.getByRole('alertdialog', { name: 'Remove selected tracks' });
  await expect(confirmation).toContainText('Favorites');
  await expect(confirmation).toContainText('One Undo restores the selection.');
  await confirmation.getByRole('button', { name: 'Cancel', exact: true }).click();
  await expect(page.getByText('5 selected', { exact: true })).toBeVisible();
  await page.getByLabel('Actions for selected tracks').click();
  await page
    .getByRole('menuitem', { name: 'Remove selected from Collections', exact: true })
    .click();
  await confirmation.getByRole('button', { name: 'Remove selected tracks', exact: true }).click();
  await expect(page.getByRole('heading', { name: 'Your collection is empty' })).toBeVisible();
  const calls = await page.evaluate(() =>
    (window as any).__calls.filter((c: any) => c.command === 'track_batch'),
  );
  expect(calls).toHaveLength(1);
  expect(calls[0].args.tracks).toHaveLength(5);
});

test('deleting a selection stops active and waiting downloads before changing Collections', async ({
  page,
}) => {
  await installTauriFixture(page, { trackCount: 5, downloadDelay: 60_000 });
  await page.goto('/collections');
  await selectFirstTrack(page);
  await page.getByRole('button', { name: 'Select All', exact: true }).click();
  await page.getByLabel('Actions for selected tracks').click();
  await page.getByRole('menuitem', { name: 'Download selected', exact: true }).click();
  await expect
    .poll(() =>
      page.evaluate(
        () => (window as any).__calls.filter((c: any) => c.command === 'download_track').length,
      ),
    )
    .toBe(1);
  await page.getByLabel('Actions for selected tracks').click();
  await page
    .getByRole('menuitem', { name: 'Remove selected from Collections', exact: true })
    .click();
  await page
    .getByRole('alertdialog')
    .getByRole('button', { name: 'Remove selected tracks', exact: true })
    .click();
  await expect(page.getByRole('heading', { name: 'Your collection is empty' })).toBeVisible();
  await page.waitForTimeout(300);
  const calls = await page.evaluate(() => (window as any).__calls);
  expect(calls.filter((c: any) => c.command === 'cancel_download')).toHaveLength(1);
  expect(calls.filter((c: any) => c.command === 'download_track')).toHaveLength(1);
  const removal = calls.findIndex(
    (c: any) => c.command === 'track_batch' && c.args.action === 'remove',
  );
  expect(calls.slice(removal + 1).some((c: any) => c.command === 'download_track')).toBe(false);
  const persisted = await page.evaluate(async () => {
    const request = indexedDB.open('resonance-downloads', 2);
    const db = await new Promise<IDBDatabase>((resolve, reject) => {
      request.onsuccess = () => resolve(request.result);
      request.onerror = () => reject(request.error);
    });
    try {
      return await new Promise<any[]>((resolve, reject) => {
        const records = db.transaction('entries').objectStore('entries').getAll();
        records.onsuccess = () => resolve(records.result.map((record) => record.job));
        records.onerror = () => reject(records.error);
      });
    } finally {
      db.close();
    }
  });
  expect(persisted).toHaveLength(5);
  expect(
    persisted.every(
      (job) => job.stage === 'cancelled' && /^[a-f0-9-]{36}$/i.test(job.cancelledByChange?.id),
    ),
  ).toBe(true);
  await page.getByRole('link', { name: 'Library', exact: true }).first().click();
  await page.getByRole('link', { name: 'Downloads', exact: true }).click();
  await expect(page).toHaveURL(/\/downloads$/);
  await page.getByRole('tab', { name: 'Download History', exact: true }).click();
  await expect(page.getByRole('list', { name: 'Download jobs' })).toBeVisible();
  await page.reload();
  await expect(page.getByRole('list', { name: 'Download jobs' }).getByRole('listitem')).toHaveCount(
    5,
  );
  await expect(page.getByRole('list', { name: 'Download jobs' })).toContainText('cancelled');
});

for (const width of [320, 375, 768, 1024, 1920]) {
  test(`long press selects without playback or overflow at ${width}px`, async ({ page }) => {
    await page.setViewportSize({ width, height: 800 });
    await installTauriFixture(page, { trackCount: 5 });
    await page.goto('/collections');
    const row = page.getByRole('row', { name: 'Play Song 00000', exact: true });
    await row.dispatchEvent('pointerdown', {
      pointerType: 'touch',
      isPrimary: true,
      clientX: 100,
      clientY: 300,
    });
    await expect(page.getByText('1 selected', { exact: true })).toBeVisible();
    await row.dispatchEvent('pointerup', { pointerType: 'touch' });
    await row.dispatchEvent('click', { detail: 1 });
    await expect(row).toHaveAttribute('aria-selected', 'true');
    await page.getByRole('row', { name: 'Play Song 00001', exact: true }).click();
    await expect(page.getByText('2 selected', { exact: true })).toBeVisible();
    const calls = await page.evaluate(() =>
      (window as any).__calls.filter((c: any) => c.command === 'resolve_stream'),
    );
    expect(calls).toHaveLength(0);
    expect(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth)).toBe(
      true,
    );
    await page.getByLabel('Clear track selection').click();
    await expect(page.getByLabel('Actions for selected tracks')).toHaveCount(0);
  });
}

test('a scrolling touch cancels long press instead of selecting', async ({ page }) => {
  await page.setViewportSize({ width: 375, height: 640 });
  await installTauriFixture(page, { trackCount: 40 });
  await page.goto('/collections');
  const from = await trackPoint(page, 2);
  const to = await trackPoint(page, 0);
  const cdp = await page.context().newCDPSession(page);
  await cdp.send('Emulation.setTouchEmulationEnabled', { enabled: true });
  await cdp.send('Input.dispatchTouchEvent', { type: 'touchStart', touchPoints: [from] });
  await cdp.send('Input.dispatchTouchEvent', { type: 'touchMove', touchPoints: [to] });
  await expect
    .poll(() => page.getByRole('main').evaluate((main) => main.scrollTop))
    .toBeGreaterThan(0);
  await cdp.send('Input.dispatchTouchEvent', { type: 'touchEnd', touchPoints: [] });
  await expect(page.getByLabel('Actions for selected tracks')).toHaveCount(0);
});
test('creates a playlist containing the selection with one native transaction', async ({
  page,
}) => {
  await installTauriFixture(page, { trackCount: 4 });
  await page.goto('/collections');
  await selectFirstTrack(page);
  await page.getByRole('button', { name: 'Select All', exact: true }).click();
  await page.getByLabel('Actions for selected tracks').click();
  await page.getByRole('menuitem', { name: 'Add selected to playlist', exact: true }).click();
  const picker = page.getByRole('menu', { name: 'Add to playlist', exact: true });
  await picker.getByRole('button', { name: 'New playlist', exact: true }).click();
  await picker.getByRole('textbox', { name: 'New playlist name' }).fill('Selection mix');
  await picker.getByRole('button', { name: 'Create playlist and add track' }).click();
  await expect(picker.getByRole('menuitemcheckbox', { name: 'Selection mix' })).toHaveAttribute(
    'aria-checked',
    'true',
  );
  const calls = await page.evaluate(() =>
    (window as any).__calls.filter((c: any) => c.command === 'track_batch'),
  );
  expect(calls).toHaveLength(1);
  expect(calls[0].args.newPlaylistName).toBe('Selection mix');
  expect(calls[0].args.tracks).toHaveLength(4);
});

test('the track menu selects just its row without an always-visible selection button', async ({
  page,
}) => {
  await installTauriFixture(page, { trackCount: 5 });
  await page.goto('/collections');
  const row = page.getByRole('row', { name: 'Play Song 00000', exact: true });
  await expect(row).toBeVisible();
  await expect(page.getByRole('button', { name: 'Select tracks', exact: true })).toHaveCount(0);
  await expect(page.getByLabel('Actions for selected tracks')).toHaveCount(0);
  await selectFirstTrack(page);
  await expect(row).toHaveAttribute('aria-selected', 'true');
  await expect(page.getByText('1 selected', { exact: true })).toBeVisible();
  await selectFirstTrack(page);
  await expect(row).toHaveAttribute('aria-selected', 'true');
  await expect(page.getByText('1 selected', { exact: true })).toBeVisible();
});

test('holding a track with a mouse selects it without playing on release', async ({ page }) => {
  await installTauriFixture(page, { trackCount: 5 });
  await page.goto('/collections');
  const row = page.getByRole('row', { name: 'Play Song 00000', exact: true });
  await expect(row).toBeVisible();
  const box = (await row.boundingBox())!;
  await page.mouse.move(box.x + 80, box.y + 25);
  await page.mouse.down();
  await expect(page.getByText('1 selected', { exact: true })).toBeVisible();
  await page.mouse.up();
  await expect(row).toHaveAttribute('aria-selected', 'true');
  await expect(page.getByRole('button', { name: 'Pause', exact: true })).toHaveCount(0);
});
test('a native touch hold selects a track without opening its context menu or starting audio', async ({
  page,
}) => {
  await page.setViewportSize({ width: 375, height: 800 });
  await installTauriFixture(page, { trackCount: 5 });
  await page.goto('/collections');
  const row = page.getByRole('row', { name: 'Play Song 00000', exact: true });
  const box = (await row.boundingBox())!;
  const cdp = await page.context().newCDPSession(page);
  await cdp.send('Emulation.setTouchEmulationEnabled', { enabled: true });
  await cdp.send('Input.dispatchTouchEvent', {
    type: 'touchStart',
    touchPoints: [{ x: box.x + 80, y: box.y + 25 }],
  });
  await expect(page.getByText('1 selected', { exact: true })).toBeVisible();
  await cdp.send('Input.dispatchTouchEvent', { type: 'touchEnd', touchPoints: [] });
  await expect(row).toHaveAttribute('aria-selected', 'true');
  await expect(page.getByRole('menu')).toHaveCount(0);
  expect(
    await page.evaluate(() =>
      (window as any).__calls.filter((c: any) => c.command === 'resolve_stream'),
    ),
  ).toHaveLength(0);
});

test('right-click on any row uses the current selection and queues it as one group', async ({
  page,
}) => {
  await installTauriFixture(page, { trackCount: 5 });
  await page.goto('/collections');
  await trackRow(page, 0).click({ button: 'right' });
  await expect(page.getByRole('menuitem', { name: 'Select track', exact: true })).toBeVisible();
  await page.getByRole('menuitem', { name: 'Select track', exact: true }).click();
  await trackRow(page, 1).click();
  await trackRow(page, 4).click({ button: 'right' });
  await expect(page.getByRole('menuitem', { name: 'Select track', exact: true })).toHaveCount(0);
  await expect(trackRow(page, 4)).toHaveAttribute('aria-selected', 'false');
  await page.getByRole('menuitem', { name: 'Queue selected last', exact: true }).click();
  await page.getByLabel('Toggle Queue').click();
  await expect(page.getByRole('list', { name: 'Playing queue' }).getByRole('listitem')).toHaveCount(
    2,
  );
});

test('a mouse drag enters selection and adds every crossed row through fast moves and reversals', async ({
  page,
}) => {
  await page.setViewportSize({ width: 1200, height: 900 });
  await installTauriFixture(page, { trackCount: 8 });
  await page.goto('/collections');
  const [first, third, fourth, fifth, seventh] = await Promise.all(
    [0, 2, 3, 4, 6].map((index) => trackPoint(page, index)),
  );
  await page.mouse.move(fifth.x, fifth.y);
  await page.mouse.down();
  await page.mouse.move(third.x, third.y);
  await page.mouse.move(fourth.x, fourth.y);
  await page.mouse.up();
  await expect(page.getByText('3 selected', { exact: true })).toBeVisible();

  await page.mouse.move(first.x, first.y);
  await page.mouse.down();
  await page.mouse.move(seventh.x, seventh.y);
  await page.mouse.up();
  await expect(page.getByText('7 selected', { exact: true })).toBeVisible();
  await expect(trackRow(page, 7)).toHaveAttribute('aria-selected', 'false');
  await expect(page.getByRole('button', { name: 'Pause', exact: true })).toHaveCount(0);
});

test('native touch drag selects after the first hold and immediately in selection mode', async ({
  page,
}) => {
  await page.setViewportSize({ width: 375, height: 800 });
  await installTauriFixture(page, { trackCount: 5, platform: 'android' });
  await page.goto('/collections');
  const [first, third, fourth, fifth] = await Promise.all(
    [0, 2, 3, 4].map((index) => trackPoint(page, index)),
  );
  const cdp = await page.context().newCDPSession(page);
  await cdp.send('Emulation.setTouchEmulationEnabled', { enabled: true });
  await cdp.send('Input.dispatchTouchEvent', { type: 'touchStart', touchPoints: [first] });
  await expect(page.getByText('1 selected', { exact: true })).toBeVisible();
  await cdp.send('Input.dispatchTouchEvent', { type: 'touchMove', touchPoints: [third] });
  await cdp.send('Input.dispatchTouchEvent', { type: 'touchEnd', touchPoints: [] });
  await expect(page.getByText('3 selected', { exact: true })).toBeVisible();

  await cdp.send('Input.dispatchTouchEvent', { type: 'touchStart', touchPoints: [fifth] });
  await cdp.send('Input.dispatchTouchEvent', { type: 'touchMove', touchPoints: [fourth] });
  await cdp.send('Input.dispatchTouchEvent', { type: 'touchEnd', touchPoints: [] });
  await expect(page.getByText('5 selected', { exact: true })).toBeVisible();
  await expect(page.getByRole('menu')).toHaveCount(0);
  await expect(page.getByRole('button', { name: 'Pause', exact: true })).toHaveCount(0);
});

test('desktop mouse selects one, toggles with Ctrl, extends with Shift, and double-clicks to play', async ({
  page,
}) => {
  await page.setViewportSize({ width: 1200, height: 800 });
  await installTauriFixture(page, { trackCount: 8, platform: 'windows' });
  await page.goto('/collections');
  const first = trackRow(page, 0);
  await expect(first).toBeVisible();
  const initialY = (await first.boundingBox())!.y;
  await first.click();
  await expect(first).toHaveAttribute('aria-selected', 'true');
  expect((await first.boundingBox())!.y).toBe(initialY);
  const columns = page.getByRole('group', { name: 'Track columns' });
  await expect(columns.getByRole('button', { name: 'Date added, sorted by Date added descending' })).toBeVisible();
  await expect(first.locator('..').getByText('1', { exact: true })).toBeVisible();
  await expect(first.locator('..')).toHaveAttribute('data-selected', 'true');
  await expect(page.getByRole('status').filter({ hasText: /^\d+ selected$/ })).toHaveCount(0);
  await expect(page.getByRole('button', { name: 'Select All', exact: true })).toHaveCount(0);
  await expect(page.getByRole('button', { name: 'Actions for selected tracks' })).toHaveCount(0);
  await expect(page.getByRole('button', { name: 'Clear track selection' })).toHaveCount(0);
  await expect(page.getByRole('button', { name: 'Actions for Song 00000' })).toHaveCount(0);
  await expect(page.getByRole('button', { name: 'Add Song 00000 to favorites' })).toBeVisible();
  const selectedRows = page.getByRole('row', { selected: true });
  await trackRow(page, 1).click({ modifiers: ['Control'] });
  await expect(selectedRows).toHaveCount(2);
  await expect(trackRow(page, 1)).toHaveCSS('outline-style', 'none');
  await trackRow(page, 4).click({ modifiers: ['Shift'] });
  await expect(selectedRows).toHaveCount(4);
  await expect(first).toHaveAttribute('aria-selected', 'false');
  await expect(trackRow(page, 3)).toHaveAttribute('aria-selected', 'true');

  await trackRow(page, 3).click({ button: 'right' });
  await expect(page.getByRole('menuitem', { name: 'Queue selected last' })).toBeVisible();
  await page.getByRole('menuitem', { name: 'Remove selected from Collections' }).click();
  const confirmation = page.getByRole('alertdialog', { name: 'Remove selected tracks' });
  await expect(confirmation.getByText('Remove 4 tracks from Collections?')).toBeVisible();
  await confirmation.getByRole('button', { name: 'Cancel', exact: true }).click();
  await expect(selectedRows).toHaveCount(4);
  await trackRow(page, 6).click({ button: 'right' });
  await expect(page.getByRole('menuitem', { name: 'Track details' })).toBeVisible();
  await expect(trackRow(page, 6)).toHaveAttribute('aria-selected', 'true');
  await expect(trackRow(page, 3)).toHaveAttribute('aria-selected', 'false');
  await page.keyboard.press('Escape');

  await first.click();
  await expect(selectedRows).toHaveCount(1);
  await expect(page.getByRole('button', { name: 'Pause', exact: true })).toHaveCount(0);
  await trackRow(page, 5).dblclick({ position: { x: 80, y: 8 } });
  const playing = page.getByRole('row', { name: 'Pause Song 00005', exact: true });
  await expect(playing).toHaveAttribute('aria-selected', 'true');
  await playing.click();
  await expect(playing).toBeVisible();
  await expect(page.getByRole('button', { name: 'Track actions', exact: true })).toBeEnabled();
  await playing.press('Shift+F10');
  await expect(page.getByRole('menuitem', { name: 'Open in YouTube' })).toBeVisible();
});

test('Shift and arrow keys extend and shrink the actual selection using one highlight', async ({ page }) => {
  await installTauriFixture(page, { trackCount: 5, platform: 'windows' });
  await page.goto('/collections');
  const second = trackRow(page, 1);
  const third = trackRow(page, 2);
  const fourth = trackRow(page, 3);
  const selected = page.getByRole('row', { selected: true });
  await second.click();
  const color = await second.locator('..').evaluate((node) => getComputedStyle(node).backgroundColor);
  await page.keyboard.press('Shift+ArrowDown');
  await expect(third).toBeFocused();
  await expect(selected).toHaveCount(2);
  for (const row of [second, third]) {
    await expect(row).toHaveAttribute('aria-selected', 'true');
    await expect(row).toHaveCSS('outline-style', 'none');
    await expect(row).toHaveCSS('background-color', 'rgba(0, 0, 0, 0)');
    await expect(row.locator('..')).toHaveCSS('background-color', color);
    await expect(row.locator('..')).toHaveCSS('border-radius', '0px');
  }
  await page.keyboard.press('Shift+ArrowDown');
  await expect(fourth).toHaveAttribute('aria-selected', 'true');
  await page.keyboard.press('Shift+ArrowUp');
  await expect(fourth).toHaveAttribute('aria-selected', 'false');
  await page.keyboard.press('Shift+ArrowUp');
  await expect(third).toHaveAttribute('aria-selected', 'false');
  await expect(second).toHaveAttribute('aria-selected', 'true');
  await page.keyboard.press('ArrowDown');
  await expect(third).toHaveAttribute('aria-selected', 'true');
  await expect(second).toHaveAttribute('aria-selected', 'false');
  await page.getByRole('searchbox', { name: 'Search tracks' }).click();
  await expect(selected).toHaveCount(0);
});

test('a docked queue and the catalogue share selection ownership and appearance', async ({ page }) => {
  await page.setViewportSize({ width: 1920, height: 800 });
  await installTauriFixture(page, { platform: 'windows', trackCount: 5, radioPages: [['Radio suggestion']] });
  await page.goto('/collections');
  await trackRow(page, 0).dblclick({ position: { x: 80, y: 8 } });
  const dock = page.getByRole('complementary', { name: 'Queue', exact: true });
  const current = dock.getByRole('button', { name: 'Play Song 00000', exact: true });
  const suggestion = dock.getByRole('button', { name: 'Play Radio suggestion from Up Next' });
  const main = trackRow(page, 1);
  await main.click();
  const color = await main.locator('..').evaluate((node) => getComputedStyle(node).backgroundColor);
  await current.click();
  await expect(main).toHaveAttribute('aria-selected', 'false');
  await expect(current).toHaveAttribute('aria-pressed', 'true');
  await expect(current.locator('..')).toHaveCSS('background-color', color);
  await suggestion.click();
  await expect(current).toHaveAttribute('aria-pressed', 'false');
  await expect(suggestion).toHaveAttribute('aria-pressed', 'true');
  await expect(suggestion.locator('..')).toHaveCSS('background-color', color);
  await main.press('Control+a');
  await expect(suggestion).toHaveAttribute('aria-pressed', 'false');
  await expect(main).toHaveAttribute('aria-selected', 'true');
  await dock.getByRole('searchbox', { name: 'Search queue' }).click();
  await expect(main).toHaveAttribute('aria-selected', 'false');
  await expect(current).toHaveAttribute('aria-current', 'true');
});

test('desktop Select All includes unloaded catalogue tracks and honors Ctrl-click exclusions', async ({
  page,
}) => {
  await page.setViewportSize({ width: 1200, height: 620 });
  await installTauriFixture(page, { trackCount: 650, platform: 'linux' });
  await page.goto('/collections');
  const first = trackRow(page, 0);
  await first.press('Control+a');
  await expect(first).toHaveAttribute('aria-selected', 'true');
  await trackRow(page, 1).click({ modifiers: ['Control'] });
  await expect(trackRow(page, 1)).toHaveAttribute('aria-selected', 'false');
  await first.click({ button: 'right' });
  await page.getByRole('menuitem', { name: 'Remove selected from Collections' }).click();
  const confirmation = page.getByRole('alertdialog', { name: 'Remove selected tracks' });
  await expect(confirmation).toContainText('Remove 649 tracks from Collections?');
  await confirmation.getByRole('button', { name: 'Remove selected tracks' }).click();
  await expect(trackRow(page, 1)).toBeVisible();
  await expect(first).toHaveCount(0);
  const ids = await page.evaluate(() =>
    (window as any).__calls
      .find((c: any) => c.command === 'track_batch')
      .args.tracks.map((track: any) => track.youtubeId),
  );
  expect(ids).toHaveLength(649);
  expect(ids).toContain('00000000649');
  expect(ids).not.toContain('00000000001');
});

test('mobile Select All uses the entire filtered catalogue at 320px', async ({ page }) => {
  await page.setViewportSize({ width: 320, height: 740 });
  await installTauriFixture(page, { trackCount: 1500, platform: 'android' });
  await page.goto('/collections');
  await page.getByRole('searchbox', { name: 'Search tracks' }).fill('Test Artist');
  const list = page.getByRole('list', { name: 'Track list' });
  await expect(list.getByRole('listitem').first()).toHaveAttribute('aria-setsize', '1499');
  await selectFirstTrack(page);
  const selectAll = page.getByRole('button', { name: 'Select All', exact: true });
  await expect(selectAll.getByText('Select All')).toBeVisible();
  await selectAll.click();
  await expect(page.getByText('1499 selected', { exact: true })).toBeVisible();
  await page.getByRole('main').evaluate((node) => {
    node.scrollTop = node.scrollHeight;
  });
  await expect(trackRow(page, 1498)).toHaveAttribute('aria-selected', 'true');
  await page.getByRole('button', { name: 'Clear track selection' }).click();
  await expect(page.getByText('1499 selected', { exact: true })).toHaveCount(0);
});

test('Escape closes the pending selection menu without changing the selection', async ({
  page,
}) => {
  await installTauriFixture(page, { trackCount: 650, scanDelay: 350, platform: 'windows' });
  await page.goto('/collections');
  const first = trackRow(page, 0);
  await first.press('Control+a');
  await first.click({ button: 'right' });
  await expect(page.getByRole('menuitem', { name: 'Loading selected tracks…' })).toBeDisabled();
  await expect(page.getByRole('menu')).toBeFocused();
  await page.keyboard.press('Escape');
  await expect(page.getByRole('menu')).toHaveCount(0);
  await expect(first).toBeFocused();
  await expect(first).toHaveAttribute('aria-selected', 'true');
  await first.click({ button: 'right' });
  await expect(page.getByRole('menuitem', { name: 'Queue selected last' })).toBeVisible();
});

for (const platform of ['macos', 'android'] as const) {
  test(`${platform} Select All only includes Explore tracks returned so far`, async ({ page }) => {
    await installTauriFixture(page, { platform });
    await page.goto('/explore');
    await page.getByLabel('Search online').fill('paginated tracks');
    await page.getByRole('button', { name: 'Search', exact: true }).click();
    const first = page.getByRole('row', { name: 'Play First search page', exact: true });
    const last = page.getByRole('row', { name: 'Play Last search page', exact: true });
    const selectAll = () =>
      platform === 'macos'
        ? first.press('Meta+a')
        : page.getByRole('button', { name: 'Select All', exact: true }).click();
    if (platform === 'android') {
      await page.getByRole('button', { name: 'Actions for First search page' }).click();
      await page.getByRole('menuitem', { name: 'Select track', exact: true }).click();
    }
    await selectAll();
    await expect(first).toHaveAttribute('aria-selected', 'true');
    const loadMore = page.getByRole('button', { name: 'Load more', exact: true });
    await expect(loadMore).toBeVisible();
    const requests = await page.evaluate(
      () => (window as any).__calls.filter((call: any) => call.command === 'search_online').length,
    );
    expect(requests).toBe(1);
    await loadMore.click();
    await expect(first).not.toHaveAttribute('aria-selected', 'true');
    await expect(last).not.toHaveAttribute('aria-selected', 'true');
    if (platform === 'android') {
      await page.getByRole('button', { name: 'Actions for First search page' }).click();
      await page.getByRole('menuitem', { name: 'Select track', exact: true }).click();
    }
    await selectAll();
    await expect(last).toHaveAttribute('aria-selected', 'true');
  });
}

test('desktop supports Command-click, keyboard playback, and a single tap on a touch display', async ({
  page,
}) => {
  await installTauriFixture(page, { trackCount: 5, platform: 'macos' });
  await page.goto('/collections');
  await trackRow(page, 1).click();
  await trackRow(page, 2).click({ modifiers: ['Meta'] });
  const selectedRows = page.getByRole('row', { selected: true });
  await expect(selectedRows).toHaveCount(2);
  await trackRow(page, 2).press('Space');
  await expect(selectedRows).toHaveCount(1);
  await trackRow(page, 1).press('Enter');
  await expect(page.getByRole('row', { name: 'Pause Song 00001', exact: true })).toBeVisible();
  await page.keyboard.press('Escape');
  await expect(selectedRows).toHaveCount(0);

  const point = await trackPoint(page, 3);
  const cdp = await page.context().newCDPSession(page);
  await cdp.send('Emulation.setTouchEmulationEnabled', { enabled: true });
  await cdp.send('Input.dispatchTouchEvent', { type: 'touchStart', touchPoints: [point] });
  await cdp.send('Input.dispatchTouchEvent', { type: 'touchEnd', touchPoints: [] });
  await cdp.detach();
  await expect(page.getByRole('row', { name: 'Pause Song 00003', exact: true })).toBeVisible();
  await expect(page.getByLabel('Clear track selection')).toHaveCount(0);
});

test('a failed offscreen Shift selection keeps the previous selection and can be retried', async ({
  page,
}) => {
  await installTauriFixture(page, { trackCount: 1500, platform: 'windows' });
  await page.goto('/collections');
  await trackRow(page, 0).click();
  await page.evaluate(() => {
    const api = (window as any).__TAURI_INTERNALS__;
    const invoke = api.invoke;
    api.invoke = (command: string, args: any) => {
      if (command === 'library_query' && args.query.offset === 400) {
        api.invoke = invoke;
        return Promise.reject(new Error('Page temporarily unavailable'));
      }
      return invoke(command, args);
    };
    const main = document.querySelector('main')!;
    main.scrollTop = main.scrollHeight;
  });
  const last = trackRow(page, 1499);
  await last.click({ modifiers: ['Shift'] });
  await expect(page.getByText(/Could not select the full range/)).toBeVisible();
  await expect(last).not.toHaveAttribute('aria-selected', 'true');
  await last.click({ modifiers: ['Shift'] });
  await expect(last).toHaveAttribute('aria-selected', 'true');
});
