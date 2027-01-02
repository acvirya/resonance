import { expect, test, type Page } from '@playwright/test';
import { installTauriFixture } from './tauri';

for (const repeat of ['queue', 'one'] as const) {
  test(`automatically continues downloaded playback offline with repeat ${repeat}`, async ({ page }) => {
    const ids = ['00000000000', '00000000001'];
    await installTauriFixture(page, {
      trackCount: ids.length,
      downloadedTrackIds: ids,
    });
    await page.addInitScript(() => {
      Object.defineProperty(navigator, 'onLine', { get: () => false });
      const play = HTMLMediaElement.prototype.play;
      HTMLMediaElement.prototype.play = function () {
        Object.assign(window, { testAudio: this });
        return play.call(this);
      };
    });
    await page.goto('/collections');
    const footer = page.locator('footer');
    const pause = footer.getByRole('button', { name: 'Pause', exact: true });
    await page.getByRole('row', { name: 'Play Song 00000', exact: true }).click();
    await expect(pause).toBeVisible();
    await page.getByRole('button', { name: 'Actions for Song 00001', exact: true }).click();
    await page.getByRole('menuitem', { name: 'Queue Last', exact: true }).click();
    await footer.getByRole('button', { name: 'Next', exact: true }).click();
    await expect(footer.getByRole('heading', { name: /Song 00001/ })).toBeVisible();
    await footer.getByRole('button', { name: 'Repeat off', exact: true }).click();
    if (repeat === 'one') await footer.getByRole('button', { name: 'Repeat queue', exact: true }).click();

    const resolved = () => page.evaluate(() => {
      const { __calls } = window as unknown as { __calls: { command: string; args: unknown }[] };
      return __calls.filter(({ command }) => command === 'resolve_stream').map(({ args }) => args);
    });
    const before = (await resolved()).length;
    await page.evaluate(() => {
      const { testAudio } = window as unknown as { testAudio: HTMLMediaElement };
      testAudio.currentTime = testAudio.duration - 0.2;
    });
    const nextIndex = repeat === 'one' ? 1 : 0;
    await expect.poll(async () => (await resolved()).slice(before)).toEqual([
      { youtubeId: ids[nextIndex], offlineOnly: true, automatic: true },
    ]);
    await expect(footer.getByRole('heading', { name: new RegExp(`Song 0000${nextIndex}`) })).toBeVisible();
    await expect(pause).toBeVisible();
    await expect.poll(async () => Number(await footer.getByLabel('Track progress').inputValue())).toBeLessThan(5);
  });
}

async function queueSaved(page: Page, count: number) {
  await expect
    .poll(() =>
      page.evaluate(async () => {
        const db = await new Promise<IDBDatabase>((resolve, reject) => {
          const request = indexedDB.open('resonance-playback', 1);
          request.onsuccess = () => resolve(request.result);
          request.onerror = () => reject(request.error);
        });
        try {
          return await new Promise<number>((resolve) => {
            const transaction = db.transaction(['state', 'chunks'], 'readonly');
            const request = transaction.objectStore('state').get('queue');
            let count = 0;
            request.onsuccess = () => {
              const header = request.result;
              if (!header) return;
              for (let i = 0; i < header.chunks; i++) {
                const chunk = transaction.objectStore('chunks').get(`${header.revision}:${i}`);
                chunk.onsuccess = () => {
                  count += chunk.result?.length ?? 0;
                };
              }
            };
            transaction.oncomplete = () => resolve(count);
          });
        } finally {
          db.close();
        }
      }),
    )
    .toBe(count);
}

for (const playing of [false, true]) {
  test(`reload retains the queue, position and settings while ${playing ? 'playing' : 'paused'}`, async ({
    page,
  }) => {
    await installTauriFixture(page, { trackCount: 3 });
    await page.goto('/collections');
    await page.getByRole('row', { name: 'Play Song 00000', exact: true }).click();
    const footer = page.locator('footer');
    await expect(footer.getByRole('button', { name: 'Pause', exact: true })).toBeVisible();
    await footer.getByRole('button', { name: 'Pause', exact: true }).click();
    await page.getByRole('button', { name: 'Actions for Song 00001', exact: true }).click();
    await page.getByRole('menuitem', { name: 'Queue Last', exact: true }).click();
    await footer.getByRole('button', { name: 'Next', exact: true }).click();
    await expect(footer.getByRole('heading', { name: 'Song 00001' })).toBeVisible();
    await footer.getByRole('button', { name: 'Pause', exact: true }).click();
    const progress = footer.getByLabel('Track progress', { exact: true });
    await progress.fill('12');
    await progress.dispatchEvent('change');
    await footer.getByLabel('Volume', { exact: true }).fill('35');
    await footer.getByRole('button', { name: 'Shuffle off', exact: true }).click();
    await footer.getByRole('button', { name: 'Repeat off', exact: true }).click();
    await queueSaved(page, 2);
    if (playing) {
      await footer.getByRole('button', { name: 'Play', exact: true }).click();
      await expect(footer.getByRole('button', { name: 'Pause', exact: true })).toBeVisible();
    }
    await page.reload();
    await expect(footer.getByRole('heading', { name: 'Song 00001' })).toBeVisible();
    await expect(footer.getByLabel('Volume', { exact: true })).toHaveValue('35');
    await expect(footer.getByRole('button', { name: 'Shuffle on', exact: true })).toBeVisible();
    await expect(footer.getByRole('button', { name: 'Repeat queue', exact: true })).toBeVisible();
    await expect(
      footer.getByRole('button', { name: playing ? 'Pause' : 'Play', exact: true }),
    ).toBeVisible();
    await expect.poll(async () => Number(await progress.inputValue())).toBeGreaterThanOrEqual(12);
    if (playing) await footer.getByRole('button', { name: 'Pause', exact: true }).click();
    else {
      const calls = await page.evaluate(
        () => (window as unknown as { __calls: { command: string }[] }).__calls,
      );
      expect(calls.filter((c) => c.command === 'resolve_stream')).toHaveLength(0);
      await progress.fill('15');
      await progress.dispatchEvent('change');
      await footer.getByRole('button', { name: 'Play', exact: true }).click();
      await expect.poll(async () => Number(await progress.inputValue())).toBeGreaterThanOrEqual(15);
      await footer.getByRole('button', { name: 'Pause', exact: true }).click();
    }
    await footer.getByRole('button', { name: 'Toggle Queue', exact: true }).click();
    const queue = page.getByRole('list', { name: 'Playing queue', exact: true });
    await expect(queue.getByRole('listitem')).toHaveCount(2);
    await expect(queue.getByRole('button').first()).toHaveAttribute(
      'aria-label',
      'Play Song 00000',
    );
    await page.getByTitle('Clear Queue', { exact: true }).click();
    await queueSaved(page, 0);
    await page.reload();
    await expect(footer.getByRole('heading', { name: 'No Track Selected' })).toBeVisible();
  });
}

test('a new app document restores paused', async ({ page, context }) => {
  await installTauriFixture(page);
  await page.goto('/collections');
  await page.getByRole('row', { name: 'Play YouTube Fixture', exact: true }).click();
  await queueSaved(page, 1);
  const next = await context.newPage();
  await installTauriFixture(next);
  await next.goto('/collections');
  await expect(
    next.locator('footer').getByRole('heading', { name: 'YouTube Fixture' }),
  ).toBeVisible();
  await expect(
    next.locator('footer').getByRole('button', { name: 'Play', exact: true }),
  ).toBeVisible();
});

test('retries an aborted queue save without requiring another queue edit', async ({ page }) => {
  await installTauriFixture(page);
  await page.addInitScript(() => {
    const put = IDBObjectStore.prototype.put;
    IDBObjectStore.prototype.put = function (value, key) {
      const request = put.call(this, value, key);
      if (this.transaction.db.name === 'resonance-playback' && key === 'queue' && value.chunks) {
        IDBObjectStore.prototype.put = put;
        sessionStorage.setItem('queue-save-aborted', 'yes');
        this.transaction.abort();
      }
      return request;
    };
  });
  await page.goto('/collections');
  await page.getByRole('row', { name: 'Play YouTube Fixture', exact: true }).click();

  await queueSaved(page, 1);
  expect(await page.evaluate(() => sessionStorage.getItem('queue-save-aborted'))).toBe('yes');
});

for (const offline of [false, true]) {
  test(`reopening keeps the remaining ${offline ? 'offline' : 'radio'} Up Next in order`, async ({ page, context }) => {
    const data = {
      platform: 'windows' as const, trackCount: 6, localRecommendations: offline,
      radioPages: [Array.from({ length: 5 }, (_, index) => `Radio track ${index + 1}`)],
    };
    await page.setViewportSize({ width: 1920, height: 800 });
    await page.route('https://i.ytimg.com/**', (route) => route.abort());
    await installTauriFixture(page, data);
    await page.goto('/collections');
    await page.getByRole('row', { name: 'Play Song 00000', exact: true }).dblclick();
    await expect(page.locator('footer').getByRole('button', { name: 'Pause', exact: true })).toBeVisible();
    if (offline) await page.getByRole('button', { name: 'Offline', exact: true }).click();
    const upNext = page.getByRole('list', { name: 'Up Next', exact: true });
    const buttons = upNext.getByRole('button', { name: /from Up Next$/ });
    await expect(buttons.nth(1)).toBeVisible();
    const played = (await buttons.first().getAttribute('aria-label'))!;
    await buttons.first().dblclick();
    await expect(upNext.getByRole('button', { name: played, exact: true })).toHaveCount(0);
    await queueSaved(page, 2);
    const remaining = await buttons.evaluateAll((nodes) => nodes.map((node) => node.getAttribute('aria-label')));
    expect(remaining.length).toBeGreaterThan(0);
    await expect.poll(() => page.evaluate(() =>
      JSON.parse(localStorage.getItem('resonance.v1.playback') ?? '{}').radio?.mode,
    )).toBe(offline ? 'offline' : 'radio');
    await page.close();

    const next = await context.newPage();
    await next.setViewportSize({ width: 1920, height: 800 });
    await next.route('https://i.ytimg.com/**', (route) => route.abort());
    await installTauriFixture(next, data);
    if (offline) await next.addInitScript(() => {
      const key = 'resonance.v1.playback';
      const saved = JSON.parse(localStorage.getItem(key) ?? '{}');
      saved.radio.suggestions.unshift({ ...saved.radio.suggestions[0], youtubeId: 'expired0000' });
      localStorage.setItem(key, JSON.stringify(saved));
    });
    await next.goto('/collections');
    await expect(next.getByRole('button', { name: offline ? 'Offline' : 'Radio', exact: true }))
      .toHaveAttribute('aria-pressed', 'true');
    const restored = next.getByRole('list', { name: 'Up Next', exact: true })
      .getByRole('button', { name: /from Up Next$/ });
    await expect(restored).toHaveCount(remaining.length);
    expect(await restored.evaluateAll((nodes) => nodes.map((node) => node.getAttribute('aria-label')))).toEqual(remaining);
    expect(await next.evaluate(() => (window as any).__calls
      .filter((call: any) => call.command === 'online_radio' || call.command === 'recommendation_local'))).toHaveLength(0);
  });
}

test('corrupt playback settings do not prevent startup or playback', async ({ page }) => {
  await installTauriFixture(page);
  await page.addInitScript(() => localStorage.setItem('resonance.v1.playback', '{broken'));
  await page.goto('/collections');
  await expect(
    page.locator('footer').getByRole('heading', { name: 'No Track Selected' }),
  ).toBeVisible();
  await page.getByRole('row', { name: 'Play YouTube Fixture', exact: true }).click();
  await expect(
    page.locator('footer').getByRole('button', { name: 'Pause', exact: true }),
  ).toBeVisible();
});

test('restores the committed queue when the local checkpoint is from an older revision', async ({
  page,
}) => {
  await installTauriFixture(page);
  await page.goto('/collections');
  await page.getByRole('row', { name: 'Play YouTube Fixture', exact: true }).click();
  const footer = page.locator('footer');
  await expect(footer.getByRole('button', { name: 'Pause', exact: true })).toBeVisible();
  await queueSaved(page, 1);
  const storedCheckpoint = () => page.evaluate(() => localStorage.getItem('resonance.v1.playback'));
  await expect.poll(storedCheckpoint).toContain('YouTube Fixture');
  const stale = (await storedCheckpoint())!;
  await footer.getByRole('button', { name: 'Toggle Queue', exact: true }).click();
  await page.getByTitle('Clear Queue', { exact: true }).click();
  await queueSaved(page, 0);
  await page.addInitScript((older) => localStorage.setItem('resonance.v1.playback', older), stale);
  await page.reload();
  await expect
    .poll(async () => JSON.parse((await storedCheckpoint()) ?? '{}').queueEmpty)
    .toBe(true);
  await expect(footer.getByRole('heading', { name: 'No Track Selected' })).toBeVisible();
});

test('saves and restores a 5000-track queue without serializing it to localStorage', async ({
  page,
}) => {
  await installTauriFixture(page);
  await page.route('https://i.ytimg.com/**', (route) => route.abort());
  await page.addInitScript(() => {
    if (localStorage.getItem('resonance.v1.playlists')) return;
    localStorage.setItem(
      'resonance.v1.playlists',
      JSON.stringify([
        {
          id: 'session',
          name: 'Session',
          tracks: Array.from({ length: 5000 }, (_, i) => ({
            id: `youtube:${String(i).padStart(11, '0')}`,
            youtubeId: String(i).padStart(11, '0'),
            title: `Session ${i}`,
            duration: 30,
            source: 'youtube',
          })),
        },
      ]),
    );
  });
  await page.goto('/playlists/session');
  await expect(page.getByRole('row', { name: 'Play Session 0', exact: true })).toBeVisible();
  await page.getByRole('button', { name: 'Play all', exact: true }).click();
  await page.locator('footer').getByRole('button', { name: 'Pause', exact: true }).click();
  await page.getByRole('link', { name: 'Settings', exact: true }).click();
  await expect(page.getByRole('heading', { name: 'Settings', exact: true })).toBeVisible();
  await queueSaved(page, 5000);
  expect(
    await page.evaluate(() => localStorage.getItem('resonance.v1.playback')?.length),
  ).toBeLessThan(2000);
  await page.reload();
  await page.locator('footer').getByRole('button', { name: 'Toggle Queue', exact: true }).click();
  const queue = page.getByRole('list', { name: 'Playing queue', exact: true });
  await expect(queue.getByRole('listitem').first()).toHaveAttribute('aria-setsize', '5000');
  await queue.getByRole('button').first().focus();
  await page.keyboard.press('End');
  await expect(queue.getByRole('button', { name: 'Play Session 4999', exact: true })).toBeFocused();
  const lookupIds = () =>
    page.evaluate(() => {
      const { __calls: calls } = window as unknown as {
        __calls: { command: string; args: { ids?: string[] } }[];
      };
      return calls
        .filter((call) => call.command === 'library_tracks')
        .flatMap((call) => call.args.ids ?? []);
    });
  await expect.poll(lookupIds).toContain('00000004999');
  const requested = await lookupIds();
  expect(requested).toContain('00000000001');
  expect(requested).not.toContain('00000002500');
  expect(requested.length).toBeLessThan(100);
});

test('concurrent full queue saves publish a complete revision', async ({ page }) => {
  await installTauriFixture(page);
  await page.goto('/');
  await expect
    .poll(() => page.evaluate(() => localStorage.getItem('resonance.v1.playback')))
    .toContain('queueRevision');
  const complete = await page.evaluate(async () => {
    const path = '/src/lib/playback/playback-session.ts';
    const { savePlaybackQueue, readPlaybackSnapshot } = await import(/* @vite-ignore */ path);
    const save = (length: number, title: string) => {
      const tracks = Array.from({ length }, (_, i) => ({
        source: 'youtube',
        id: 'youtube:abcdefghijk',
        youtubeId: 'abcdefghijk',
        queueEntryId: `entry-${i}`,
        title,
        duration: 1,
      }));
      return savePlaybackQueue(tracks, () => ({
        currentTrack: tracks[0],
        currentTime: 0,
        volume: 50,
        isShuffled: false,
        repeatMode: 'off',
        history: [],
        wasPlaying: false,
      }));
    };
    const writes = await Promise.all([save(401, 'Short'), save(2001, 'Long')]);
    const snapshot = await readPlaybackSnapshot();
    const winner = writes.find((value) => value.revision === snapshot?.revision);
    return (
      !!winner &&
      snapshot.tracks.length === winner.tracks.length &&
      snapshot.checkpoint.currentTrack.title === winner.tracks[0].title &&
      snapshot.tracks.every(
        (track: { title: string; queueEntryId: string }, i: number) =>
          track.title === winner.tracks[i].title &&
          track.queueEntryId === winner.tracks[i].queueEntryId,
      )
    );
  });
  expect(complete).toBe(true);
});

test('rebuilds shifted queue chunks before applying metadata edits', async ({ page }) => {
  await installTauriFixture(page, { trackCount: 0 });
  await page.goto('/');
  await expect.poll(() => page.evaluate(() => localStorage.getItem('resonance.v1.playback')))
    .toContain('queueRevision');
  const result = await page.evaluate(async () => {
    const path = '/src/lib/playback/playback-session.ts';
    const { savePlaybackQueue, readPlaybackSnapshot } = await import(/* @vite-ignore */ path);
    const tracks = Array.from({ length: 202 }, (_, index) => ({
      id: 'youtube:abcdefghijk', source: 'youtube', youtubeId: 'abcdefghijk',
      title: index === 1 ? null : 'Original', duration: 60, queueEntryId: String(index),
    }));
    const checkpoint = () => ({
      currentTrack: tracks[0], currentTime: 0, history: [], wasPlaying: false,
      isShuffled: false, repeatMode: 'off', volume: 35,
    });
    // Emulate an old session where the first chunk contains only 199 valid entries.
    await savePlaybackQueue(tracks, checkpoint);
    const recovered = await readPlaybackSnapshot();
    const edited = [...recovered.tracks];
    edited[0] = { ...edited[0], title: 'Edited' };
    await savePlaybackQueue(edited, checkpoint, recovered);
    const { tracks: saved } = await readPlaybackSnapshot();
    return {
      count: saved.length,
      title: saved[0].title,
      tail: saved.slice(-3).map((track: { queueEntryId: string }) => track.queueEntryId),
    };
  });
  expect(result).toEqual({ count: 201, title: 'Edited', tail: ['199', '200', '201'] });
});

test('commits only affected chunks and recovers the old snapshot after an aborted metadata write', async ({
  page,
}) => {
  await installTauriFixture(page, { trackCount: 0 });
  await page.goto('/');
  await expect
    .poll(() => page.evaluate(() => localStorage.getItem('resonance.v1.playback')))
    .toContain('queueRevision');
  const result = await page.evaluate(async () => {
    const path = '/src/lib/playback/playback-session.ts';
    const { savePlaybackQueue, readPlaybackSnapshot, selectPlaybackCheckpoint } = await import(
      /* @vite-ignore */ path
    );
    const tracks = Array.from({ length: 401 }, (_, index) => ({
      id: 'youtube:abcdefghijk',
      source: 'youtube',
      youtubeId: 'abcdefghijk',
      title: 'Original',
      duration: 60,
      queueEntryId: `occurrence-${index}`,
    }));
    const checkpoint = {
      currentTrack: tracks[0],
      currentTime: 25,
      history: [],
      wasPlaying: false,
      isShuffled: false,
      repeatMode: 'off',
      volume: 35,
    };
    const before = await savePlaybackQueue(tracks, () => checkpoint);
    const edited = [...tracks];
    edited[0] = { ...edited[0], title: 'First edit' };
    edited[400] = { ...edited[400], title: 'Last edit' };
    const editedCheckpoint = { ...checkpoint, currentTrack: edited[0], currentTime: 30 };
    const put = IDBObjectStore.prototype.put;
    const written: string[] = [];
    let abort = true;
    IDBObjectStore.prototype.put = function (value, key) {
      if (this.transaction.db.name === 'resonance-playback') {
        if (this.name === 'chunks') written.push(String(key));
        if (abort && this.name === 'state') {
          const request = put.call(this, value, key);
          this.transaction.abort();
          return request;
        }
      }
      return put.call(this, value, key);
    };
    let failed = false;
    let aborted;
    let patched;
    let metadataWrites;
    try {
      try {
        await savePlaybackQueue(edited, () => editedCheckpoint, before);
      } catch {
        failed = true;
      }
      aborted = await readPlaybackSnapshot();
      written.length = 0;
      abort = false;
      patched = await savePlaybackQueue(edited, () => editedCheckpoint, before);
      await savePlaybackQueue(
        edited.map((track) => ({ ...track, inLibrary: true })),
        () => editedCheckpoint,
        patched,
      );
      metadataWrites = [...written];
    } finally {
      IDBObjectStore.prototype.put = put;
    }
    const snapshot = await readPlaybackSnapshot();
    const recovered = selectPlaybackCheckpoint(snapshot, {
      ...checkpoint,
      queueRevision: before.revision,
    });
    const reordered = await savePlaybackQueue(
      [...edited].reverse(),
      () => editedCheckpoint,
      patched,
    );
    const afterReorder = await readPlaybackSnapshot();
    return {
      failed,
      oldSnapshotIntact:
        aborted.revision === before.revision &&
        !aborted.metadataRevision &&
        aborted.tracks.every((track: { title: string }) => track.title === 'Original'),
      sameQueueRevision: snapshot.revision === before.revision,
      metadataRevision: snapshot.metadataRevision,
      metadataWrites: metadataWrites.map((key) => key.split(':')[1]),
      titles: [snapshot.tracks[0].title, snapshot.tracks[200].title, snapshot.tracks[400].title],
      recoveredTime: recovered.currentTime,
      reordered:
        reordered.revision !== before.revision &&
        afterReorder.tracks[0].queueEntryId === 'occurrence-400',
    };
  });
  expect(result).toEqual({
    failed: true,
    oldSnapshotIntact: true,
    sameQueueRevision: true,
    metadataRevision: expect.any(String),
    metadataWrites: ['0', '2'],
    titles: ['First edit', 'Original', 'Last edit'],
    recoveredTime: 30,
    reordered: true,
  });
});
