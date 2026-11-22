import { expect, test } from '@playwright/test';
import { mkdir, writeFile } from 'node:fs/promises';
import { dirname } from 'node:path';
import { installTauriFixture } from './tauri';

test('measure durable writes during metadata edits to a 5000-track playback queue', async ({
  browser,
}) => {
  test.skip(!process.env.RESONANCE_BENCHMARK, 'Opt-in measured benchmark');
  test.setTimeout(150_000);
  const samples = [];
  for (const edits of [1, 8]) {
    for (let run = 0; run < 5; run++) {
      const page = await browser.newPage({ viewport: { width: 1024, height: 800 } });
      try {
        await installTauriFixture(page, { trackCount: 0 });
        await page.goto('/');
        const result = await page.evaluate(async (edits) => {
          const queuePath = '/src/lib/playback/queue.svelte.ts';
          const cataloguePath = '/src/lib/services/catalogue.ts';
          const { queue } = await import(/* @vite-ignore */ queuePath);
          const { replaceCatalogueTrack } = await import(/* @vite-ignore */ cataloguePath);
          const count = 5000;
          const tracks = Array.from({ length: count }, (_, index) => {
            const youtubeId = String(index).padStart(11, '0');
            return {
              id: `youtube:${youtubeId}`,
              youtubeId,
              title: `Benchmark ${index}`,
              source: 'youtube',
              duration: 180,
            };
          });
          const delay = (ms: number) => new Promise((resolve) => setTimeout(resolve, ms));
          const waitUntil = async (predicate: () => boolean) => {
            const deadline = performance.now() + 10_000;
            while (!predicate()) {
              if (performance.now() > deadline) throw new Error('Playback checkpoint timed out');
              await delay(5);
            }
          };
          const checkpoint = () => JSON.parse(localStorage.getItem('resonance.v1.playback') ?? '{}');
          queue.queue = tracks;
          queue.currentTrack = queue.queue[0];
          await waitUntil(() => checkpoint().currentTrack?.title === tracks[0].title);
          if (queue.queue.length !== count || !checkpoint().queueRevision)
            throw new Error('Initial queue was not committed');

          let chunkWrites = 0;
          let entriesWritten = 0;
          let chunkDeletes = 0;
          let commits = 0;
          const put = IDBObjectStore.prototype.put;
          const remove = IDBCursor.prototype.delete;
          IDBObjectStore.prototype.put = function (value, key) {
            if (this.transaction.db.name === 'resonance-playback') {
              if (this.name === 'chunks') {
                chunkWrites++;
                entriesWritten += value.length;
              }
              if (this.name === 'state' && key === 'queue') {
                this.transaction.addEventListener('complete', () => commits++, { once: true });
              }
            }
            return put.call(this, value, key);
          };
          IDBCursor.prototype.delete = function () {
            const source = this.source;
            if (
              source instanceof IDBObjectStore &&
              source.name === 'chunks' &&
              source.transaction.db.name === 'resonance-playback'
            )
              chunkDeletes++;
            return remove.call(this);
          };
          const longTasks: number[] = [];
          const observer = new PerformanceObserver((list) => {
            longTasks.push(...list.getEntries().map((entry) => entry.duration));
          });
          observer.observe({ type: 'longtask' });
          let frame = 0;
          let lastFrame = 0;
          let longestFrameGapMs = 0;
          const measureFrame = (time: number) => {
            if (lastFrame) longestFrameGapMs = Math.max(longestFrameGapMs, time - lastFrame);
            lastFrame = time;
            frame = requestAnimationFrame(measureFrame);
          };
          frame = requestAnimationFrame(measureFrame);
          const start = performance.now();
          try {
            for (let remaining = edits - 1; remaining >= 0; remaining--) {
              const index = remaining * 401;
              replaceCatalogueTrack({ ...queue.queue[index], title: `Edited ${index}` });
              if (remaining) await delay(10);
            }
            const submitted = performance.now();
            // The active track is edited last; its checkpoint identifies the final commit.
            await waitUntil(() => checkpoint().currentTrack?.title === 'Edited 0');
            const committed = performance.now();
            const snapshot = await new Promise<IDBDatabase>((resolve, reject) => {
              const request = indexedDB.open('resonance-playback');
              request.onsuccess = () => resolve(request.result);
              request.onerror = () => reject(request.error);
            });
            try {
              await new Promise<void>((resolve, reject) => {
                const tx = snapshot.transaction(['state', 'chunks'], 'readonly');
                const header = tx.objectStore('state').get('queue');
                tx.oncomplete = () => resolve();
                tx.onerror = () => reject(tx.error);
                header.onsuccess = () => {
                  for (let i = 0; i < edits; i++) {
                    const index = i * 401;
                    const key = `${header.result.revision}:${Math.floor(index / 200)}`;
                    const chunk = tx.objectStore('chunks').get(key);
                    chunk.onsuccess = () => {
                      if (chunk.result?.[index % 200]?.title !== `Edited ${index}`)
                        reject(new Error(`Edit ${index} was not persisted`));
                    };
                  }
                };
              });
            } finally {
              snapshot.close();
            }
            return {
              edits,
              chunkWrites,
              entriesWritten,
              chunkDeletes,
              commits,
              burstToCommitMs: committed - start,
              lastEditToCommitMs: committed - submitted,
              longestFrameGapMs,
              longTasks,
            };
          } finally {
            observer.disconnect();
            cancelAnimationFrame(frame);
            IDBObjectStore.prototype.put = put;
            IDBCursor.prototype.delete = remove;
          }
        }, edits);
        samples.push(result);
      } finally {
        await page.close();
      }
    }
  }
  const path = process.env.RESONANCE_REPORT ?? '.svelte-kit/playback-session-benchmark.json';
  await mkdir(dirname(path), { recursive: true });
  const report = {
    scope: 'Chromium, real IndexedDB and Playback lifecycle, 5,000 queue entries, catalogue metadata projected at 10 ms intervals, native commands simulated',
    samples,
  };
  await writeFile(path, JSON.stringify(report, null, 2));
  console.log(JSON.stringify(report));
  expect(samples).toHaveLength(10);
});
