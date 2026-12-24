import { test, expect } from '@playwright/test';
import { installTauriFixture } from './tauri';

test('upgrades the published IndexedDB v1 snapshot atomically and persists only changed jobs', async ({
  page,
}) => {
  await installTauriFixture(page);
  await page.goto('/');
  const result = await page.evaluate(async () => {
    const modulePath = '/src/lib/downloads/download-session.ts';
    const { downloadRepository: repo } = await import(/* @vite-ignore */ modulePath);
    const done = (tx: IDBTransaction) =>
      new Promise<void>((resolve, reject) => {
        tx.oncomplete = () => resolve();
        tx.onabort = () => reject(tx.error);
      });
    await new Promise<void>((resolve, reject) => {
      const r = indexedDB.deleteDatabase('resonance-downloads');
      r.onsuccess = () => resolve();
      r.onerror = () => reject(r.error);
    });
    const legacy = await new Promise<IDBDatabase>((resolve) => {
      const r = indexedDB.open('resonance-downloads', 1);
      r.onupgradeneeded = () => {
        r.result.createObjectStore('jobs');
        r.result.createObjectStore('state');
      };
      r.onsuccess = () => resolve(r.result);
    });
    const job = (i: number) => ({
      jobId: `job-${i}`,
      stage: 'failed',
      track: {
        id: `youtube:${String(i).padStart(11, '0')}`,
        youtubeId: String(i).padStart(11, '0'),
        title: `Song ${i}`,
        source: 'youtube',
        duration: 30,
      },
      percent: 40,
    });
    const tx = legacy.transaction(['jobs', 'state'], 'readwrite');
    tx.objectStore('state').put({ id: 'published', chunks: 2 }, 'snapshot');
    tx.objectStore('jobs').put([job(0), job(1)], 'published:0');
    tx.objectStore('jobs').put([job(2)], 'published:1');
    tx.objectStore('jobs').put([job(999)], 'unpublished:0');
    await done(tx);
    legacy.close();
    const migrated = await repo.read();
    let puts = 0;
    const counterWrites: number[] = [];
    const original = IDBObjectStore.prototype.put;
    IDBObjectStore.prototype.put = function (...args: Parameters<typeof original>) {
      if (this.name === 'entries') puts++;
      if (this.name === 'state' && args[1] === 'nextOrder') counterWrites.push(args[0]);
      return original.apply(this, args);
    };
    try {
      await repo.apply({ upsert: Array.from({ length: 5000 }, (_, i) => job(i)), remove: [] });
      puts = 0;
      await repo.apply({ upsert: [{ ...job(2300), stage: 'completed' }], remove: ['job-4'] });
    } finally {
      IDBObjectStore.prototype.put = original;
    }
    const jobs = await repo.read();
    return {
      migrated: migrated.map((j: any) => j.jobId),
      puts,
      counterWrites,
      count: jobs.length,
      changed: jobs.find((j: any) => j.jobId === 'job-2300')?.stage,
      first: jobs[0].jobId,
      last: jobs.at(-1)?.jobId,
    };
  });
  expect(result).toEqual({
    migrated: ['job-0', 'job-1', 'job-2'],
    puts: 1,
    counterWrites: [5000],
    count: 4999,
    changed: 'completed',
    first: 'job-0',
    last: 'job-4999',
  });
});

test('incomplete v1 migration aborts without losing the old database and can be retried', async ({
  page,
}) => {
  const uncaught: Error[] = [];
  page.on('pageerror', (error) => uncaught.push(error));
  await installTauriFixture(page);
  await page.goto('/');
  const result = await page.evaluate(async () => {
    const modulePath = '/src/lib/downloads/download-session.ts';
    const { downloadRepository: repo } = await import(/* @vite-ignore */ modulePath);
    const open = (version?: number) =>
      new Promise<IDBDatabase>((resolve, reject) => {
        const r = version
          ? indexedDB.open('resonance-downloads', version)
          : indexedDB.open('resonance-downloads');
        r.onupgradeneeded = () => {
          r.result.createObjectStore('jobs');
          r.result.createObjectStore('state');
        };
        r.onsuccess = () => resolve(r.result);
        r.onerror = () => reject(r.error);
      });
    const done = (tx: IDBTransaction) =>
      new Promise<void>((resolve, reject) => {
        tx.oncomplete = () => resolve();
        tx.onabort = () => reject(tx.error);
      });
    await new Promise<void>((resolve) => {
      indexedDB.deleteDatabase('resonance-downloads').onsuccess = () => resolve();
    });
    let db = await open(1);
    let tx = db.transaction(['jobs', 'state'], 'readwrite');
    tx.objectStore('state').put({ id: 'saved', chunks: 2 }, 'snapshot');
    tx.objectStore('jobs').put([], 'saved:0');
    await done(tx);
    db.close();
    let rejected = false;
    try {
      await repo.read();
    } catch {
      rejected = true;
    }
    db = await open();
    const version = db.version;
    tx = db.transaction(['jobs'], 'readwrite');
    tx.objectStore('jobs').put([], 'saved:1');
    await done(tx);
    db.close();
    const restored = await repo.read();
    // Inject transaction abort after a write: no partly persisted queue may survive.
    const original = IDBObjectStore.prototype.put;
    IDBObjectStore.prototype.put = function (...args: Parameters<typeof original>) {
      const request = original.apply(this, args);
      if (this.name === 'entries') this.transaction.abort();
      return request;
    };
    let aborted = false;
    try {
      await repo.apply({
        upsert: [
          {
            jobId: 'failure',
            stage: 'failed',
            track: {
              id: 'youtube:abcdefghijk',
              youtubeId: 'abcdefghijk',
              source: 'youtube',
              title: 'Failure',
              duration: 1,
            },
          },
        ],
        remove: [],
      });
    } catch {
      aborted = true;
    } finally {
      IDBObjectStore.prototype.put = original;
    }
    return {
      rejected,
      version,
      count: restored.length,
      aborted,
      after: (await repo.read()).length,
    };
  });
  expect(result).toEqual({ rejected: true, version: 1, count: 0, aborted: true, after: 0 });
  expect(uncaught).toEqual([]);
});
