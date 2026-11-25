import { test, expect } from '@playwright/test';
import { writeFile } from 'node:fs/promises';
import { cpus, platform, arch } from 'node:os';
import { installTauriFixture } from './tauri';

test('measure 100k catalogue UI readiness, input-to-paint, long tasks and memory', async ({
  browser,
}, testInfo) => {
  test.skip(
    !process.env.RESONANCE_BENCHMARK,
    'Opt-in benchmark; timings are measurements, not correctness thresholds.',
  );
  test.setTimeout(180_000);
  const readiness: number[] = [],
    jump: number[] = [],
    search: number[] = [],
    click: number[] = [];
  const memory: number[] = [],
    longTasks: number[] = [],
    nodes: number[] = [];
  // Prime Vite compilation outside the timed samples. Each sample has a fresh browser context.
  const prime = await browser.newPage();
  await installTauriFixture(prime);
  await prime.goto('/collections');
  await expect(prime.getByLabel('Search tracks')).toBeVisible();
  await prime.close();
  for (let i = 0; i < 5; i++) {
    const page = await browser.newPage({ viewport: { width: 1024, height: 800 } });
    await installTauriFixture(page, { trackCount: 100_000 });
    await page.addInitScript(() => {
      (window as any).__longTasks = [];
      new PerformanceObserver((list) => {
        (window as any).__longTasks.push(...list.getEntries().map((e) => e.duration));
      }).observe({ type: 'longtask', buffered: true });
    });
    const profile = await page.context().newCDPSession(page);
    await profile.send('Profiler.enable');
    await profile.send('Profiler.start');
    await page.goto('/collections');
    const list = page.getByRole('list', { name: 'Track list', exact: true });
    await expect(list.getByRole('listitem').first()).toHaveAttribute('aria-setsize', '100000');
    await expect(list.getByRole('row', { name: 'Play Song 00000', exact: true })).toBeInViewport();
    readiness.push(await page.evaluate(() => performance.now()));
    const times = await page.evaluate(async () => {
      const nextPaint = () =>
        new Promise<void>((r) => requestAnimationFrame(() => requestAnimationFrame(() => r())));
      const wait = (predicate: () => boolean) =>
        new Promise<void>((resolve) => {
          if (predicate()) return resolve();
          const observer = new MutationObserver(() => {
            if (predicate()) {
              observer.disconnect();
              resolve();
            }
          });
          observer.observe(document.body, { subtree: true, childList: true, attributes: true });
        });
      const main = document.querySelector('main')!;
      const beforeJump = performance.now();
      main.scrollTop = 5008 * 64;
      await wait(() => !!document.querySelector('[aria-label="Play Song 05008"]'));
      await nextPaint();
      const jump = performance.now() - beforeJump;
      const input = document.querySelector<HTMLInputElement>('[aria-label="Search tracks"]')!;
      const beforeSearch = performance.now();
      input.value = 'Song 00001';
      input.dispatchEvent(new Event('input', { bubbles: true }));
      await wait(
        () =>
          !!document.querySelector('[aria-label="Play Song 00001"]') &&
          !document.querySelector('[aria-label="Play Song 00000"]'),
      );
      await nextPaint();
      const search = performance.now() - beforeSearch;
      const button = document.querySelector<HTMLButtonElement>(
        '[aria-label="Add Song 00001 to favorites"]',
      )!;
      const beforeClick = performance.now();
      button.click();
      await wait(() => !!document.querySelector('[aria-label="Remove Song 00001 from favorites"]'));
      await nextPaint();
      return { jump, search, click: performance.now() - beforeClick };
    });
    jump.push(times.jump);
    search.push(times.search);
    click.push(times.click);
    const { profile: cpuProfile } = await profile.send('Profiler.stop');
    await writeFile(`.svelte-kit/browser-cpu-${i}.json`, JSON.stringify(cpuProfile));
    await testInfo.attach(`cpu-sample-${i}`, {
      body: JSON.stringify(cpuProfile),
      contentType: 'application/json',
    });
    const cdp = profile;
    await cdp.send('HeapProfiler.collectGarbage');
    // Runtime heap provides the actual JS heap; IPC fixture data is included in this figure.
    const heap = await cdp.send('Runtime.getHeapUsage');
    memory.push(heap.usedSize / 1024 ** 2);
    nodes.push((await cdp.send('Memory.getDOMCounters')).nodes);
    longTasks.push(...(await page.evaluate(() => (window as any).__longTasks as number[])));
    await page.close();
  }
  const distribution = (values: number[]) => {
    const sorted = [...values].sort((a, b) => a - b);
    return {
      samples: sorted.length,
      p50: sorted[Math.floor(sorted.length / 2)],
      p95: sorted[Math.min(sorted.length - 1, Math.ceil(sorted.length * 0.95) - 1)],
      max: sorted.at(-1),
    };
  };
  const result = {
    tracks: 100000,
    environment: {
      platform: platform(),
      arch: arch(),
      cpu: cpus()[0]?.model,
      logicalCores: cpus().length,
      browser: browser.version(),
    },
    scope:
      'Chromium 1024x800; Vite primed; fresh browser contexts; synthetic IPC catalogue includes 100k fixture tracks in JS memory; excludes real Tauri/native startup and network',
    readinessMs: distribution(readiness),
    scrollbarJumpToPaintMs: distribution(jump),
    searchInputToPaintMs: distribution(search),
    favoriteClickToPaintMs: distribution(click),
    heapUsedMiB: distribution(memory),
    domNodes: distribution(nodes),
    longTaskMs: distribution(longTasks),
  };
  await writeFile('.svelte-kit/browser-benchmark.json', JSON.stringify(result, null, 2));
  await testInfo.attach('browser-benchmark', {
    body: JSON.stringify(result, null, 2),
    contentType: 'application/json',
  });
  console.log(JSON.stringify(result));
});
