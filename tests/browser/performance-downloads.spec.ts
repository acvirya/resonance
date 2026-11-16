import { test, expect } from '@playwright/test';
import { writeFile } from 'node:fs/promises';
import { installTauriFixture } from './tauri';

test('measure 10k recovered jobs, batched progress and input responsiveness', async ({
  browser,
}) => {
  test.skip(!process.env.RESONANCE_BENCHMARK, 'Opt-in measured benchmark');
  test.setTimeout(180_000);
  const samples = [];
  for (let sample = 0; sample < 5; sample++) {
    const page = await browser.newPage({ viewport: { width: 1024, height: 800 } });
    await installTauriFixture(page, { trackCount: 0, downloadDelay: 60_000 });
    await page.goto('/');
    await expect(page.getByRole('link', { name: 'Library', exact: true }).first()).toBeVisible();
    await page.evaluate(async () => {
      const db = await new Promise<IDBDatabase>((resolve, reject) => {
        const request = indexedDB.open('resonance-downloads', 2);
        request.onsuccess = () => resolve(request.result);
        request.onerror = () => reject(request.error);
      });
      const tx = db.transaction(['entries', 'state'], 'readwrite');
      for (let i = 0; i < 10000; i++) {
        const title = `Job ${String(i).padStart(5, '0')}`,
          youtubeId = String(i).padStart(11, '0');
        tx.objectStore('entries').put({
          jobId: `job-${i}`,
          order: i,
          job: {
            jobId: `job-${i}`,
            track: {
              id: `youtube:${youtubeId}`,
              youtubeId,
              source: 'youtube',
              title,
              duration: 30,
            },
            stage: 'interrupted',
            percent: null,
          },
        });
      }
      tx.objectStore('state').put(10000, 'nextOrder');
      await new Promise<void>((resolve, reject) => {
        tx.oncomplete = () => resolve();
        tx.onerror = () => reject(tx.error);
      });
      db.close();
    });
    await page.addInitScript(() => {
      (window as any).__downloadTasks = [];
      new PerformanceObserver((list) =>
        (window as any).__downloadTasks.push(...list.getEntries().map((e) => e.duration)),
      ).observe({ type: 'longtask', buffered: true });
    });
    const cdp = await page.context().newCDPSession(page);
    await cdp.send('Profiler.enable');
    await cdp.send('Profiler.start');
    await page.goto('/downloads?tab=history');
    await expect(page.getByLabel('Retry download Job 00000')).toBeVisible();
    const readiness = await page.evaluate(() => performance.now());
    const retry = await page.evaluate(async () => {
      const start = performance.now();
      document.querySelector<HTMLButtonElement>('[aria-label="Retry download Job 00000"]')!.click();
      await new Promise<void>((resolve) => {
        const observer = new MutationObserver(() => {
          if (document.querySelector('[aria-label="Cancel download Job 00000"]')) {
            observer.disconnect();
            requestAnimationFrame(() => requestAnimationFrame(() => resolve()));
          }
        });
        observer.observe(document.body, { subtree: true, childList: true, attributes: true });
      });
      const feedback = performance.now() - start;
      await new Promise<void>((resolve) => {
        const observer = new MutationObserver(() => {
          if (document.querySelector('[aria-label="Download progress for Job 00000"]')) {
            observer.disconnect();
            requestAnimationFrame(() => requestAnimationFrame(() => resolve()));
          }
        });
        observer.observe(document.body, { subtree: true, childList: true, attributes: true });
      });
      return { retryClickToPaintMs: feedback, firstProgressMs: performance.now() - start };
    });
    const progress = await page.evaluate(async () => {
      const before = performance.now();
      for (let i = 0; i < 1000; i++)
        (window as any).__emitNative('download-progress', {
          jobId: 'job-0',
          percent: i / 10,
          stage: 'downloading',
        });
      const dispatch = performance.now() - before;
      const inputBefore = performance.now();
      document
        .querySelector<HTMLButtonElement>('[aria-label="Cancel download Job 00000"]')!
        .click();
      await new Promise<void>((resolve) => {
        const observer = new MutationObserver(() => {
          if (document.querySelector('[aria-label="Retry download Job 00000"]')) {
            observer.disconnect();
            requestAnimationFrame(() => requestAnimationFrame(() => resolve()));
          }
        });
        observer.observe(document.body, { subtree: true, childList: true, attributes: true });
      });
      return {
        dispatch1000EventsMs: dispatch,
        cancelClickToPaintMs: performance.now() - inputBefore,
      };
    });
    await page.getByRole('button', { name: 'Resume interrupted downloads' }).click();
    await page.getByRole('link', { name: 'Settings', exact: true }).first().click();
    await expect(page.getByRole('heading', { name: 'Settings', exact: true })).toBeVisible();
    const { profile } = await cdp.send('Profiler.stop');
    await writeFile(`.svelte-kit/download-cpu-${sample}.json`, JSON.stringify(profile));
    const heap = await cdp.send('Runtime.getHeapUsage');
    const longTasks = await page.evaluate(() => (window as any).__downloadTasks);
    samples.push({
      readinessMs: readiness,
      ...retry,
      ...progress,
      heapUsedMiB: heap.usedSize / 1024 ** 2,
      longTasks,
    });
    await page.close();
  }
  const report = {
    scope:
      'Chromium 1024x800; 10,000 real IndexedDB records; actual DownloadStore and virtual list; native transfer IPC is a delayed fixture; progress storm followed by cancellation and navigation during bulk Resume',
    samples,
  };
  await writeFile('.svelte-kit/downloads-benchmark.json', JSON.stringify(report, null, 2));
  console.log(JSON.stringify(report));
});
