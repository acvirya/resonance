import { spawn, execFile } from 'node:child_process';
import { promisify } from 'node:util';
import { resolve, dirname } from 'node:path';
import { mkdtemp, mkdir, writeFile } from 'node:fs/promises';
import { tmpdir, cpus } from 'node:os';
import { chromium, expect } from '@playwright/test';
import { assertIsolatedTestExecutable } from './native-profile.mjs';
const exec = promisify(execFile);
const executable = resolve(
  process.argv[2] ?? 'src-tauri/target/x86_64-pc-windows-msvc/release/tauri-app.exe',
);
await assertIsolatedTestExecutable(executable);
const seed = resolve(
  'src-tauri/target/x86_64-pc-windows-msvc/release/resonance-benchmark-fixture.exe',
);
const output = resolve(process.env.RESONANCE_REPORT ?? '.svelte-kit/native-app-benchmark.json');
const profile = await mkdtemp(resolve(tmpdir(), 'resonance-native-bench-'));
await exec(seed, [profile, process.env.RESONANCE_TRACKS ?? '100000'], { windowsHide: true });
const pause = (ms) => new Promise((r) => setTimeout(r, ms));
const startup = [],
  clicks = [],
  searches = [],
  ipc = [],
  memories = [],
  tasks = [],
  errors = [];
let owned;
async function memory(pid) {
  const { stdout } = await exec(
    'powershell.exe',
    [
      '-NoProfile',
      '-File',
      resolve('tools/windows/process-tree.ps1'),
      '-RootProcessId',
      String(pid),
    ],
    { windowsHide: true },
  );
  return JSON.parse(stdout.replace(/^\uFEFF/, ''));
}
try {
  for (let sample = 0; sample < Number(process.env.RESONANCE_SAMPLES ?? 5); sample++) {
    const port = 9325;
    const began = performance.now();
    owned = spawn(executable, [], {
      windowsHide: true,
      env: {
        ...process.env,
        RESONANCE_TEST_PROFILE: profile,
        WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS: `--remote-debugging-port=${port}`,
      },
      stdio: 'ignore',
    });
    let browser;
    for (let i = 0; i < 300; i++) {
      if (owned.exitCode !== null) throw new Error(`Application exited ${owned.exitCode}`);
      try {
        browser = await chromium.connectOverCDP(`http://127.0.0.1:${port}`);
        break;
      } catch {
        await pause(100);
      }
    }
    if (!browser) throw new Error('No WebView2 CDP target');
    const context = browser.contexts()[0];
    let page = context.pages().find((p) => p.url().includes('tauri')) ?? context.pages()[0];
    if (!page) page = await context.waitForEvent('page');
    await page.waitForURL(/tauri[.:]/);
    await page.waitForLoadState('domcontentloaded');
    await expect(page.getByRole('link', { name: 'Library', exact: true }).first()).toBeVisible();
    page.on('pageerror', (e) => errors.push(e.message));
    const cdp = await context.newCDPSession(page);
    await cdp.send('Performance.enable');
    await cdp.send('Profiler.enable');
    await cdp.send('Profiler.start');
    await page.evaluate(() => {
      window.__benchTasks = [];
      new PerformanceObserver((list) =>
        window.__benchTasks.push(
          ...list.getEntries().map((e) => ({ start: e.startTime, duration: e.duration })),
        ),
      ).observe({ type: 'longtask', buffered: true });
    });
    await page.getByRole('link', { name: 'Library', exact: true }).first().click();
    await page.getByRole('link', { name: 'Collections', exact: true }).first().click();
    await expect(page.getByRole('row', { name: 'Play Song 00000', exact: true })).toBeVisible();
    startup.push(performance.now() - began);
    const timing = await page.evaluate(async () => {
      const paint = () => new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(r)));
      const wait = (predicate) =>
        new Promise((resolve) => {
          if (predicate()) return resolve();
          const observer = new MutationObserver(() => {
            if (predicate()) {
              observer.disconnect();
              resolve();
            }
          });
          observer.observe(document.body, { childList: true, subtree: true, attributes: true });
        });
      const input = document.querySelector('[aria-label="Search tracks"]');
      let before = performance.now();
      input.value = 'Song 00001';
      input.dispatchEvent(new Event('input', { bubbles: true }));
      await wait(
        () =>
          !!document.querySelector('[aria-label="Play Song 00001"]') &&
          !document.querySelector('[aria-label="Play Song 00000"]'),
      );
      await paint();
      const search = performance.now() - before;
      const button =
        document.querySelector('[aria-label="Add Song 00001 to favorites"]') ??
        document.querySelector('[aria-label="Remove Song 00001 from favorites"]');
      const desired = button.getAttribute('aria-pressed') !== 'true';
      before = performance.now();
      button.click();
      await wait(() => button.getAttribute('aria-pressed') === String(desired));
      await paint();
      const click = performance.now() - before;
      before = performance.now();
      await window.__TAURI_INTERNALS__.invoke('library_query', { query: { limit: 200 } });
      const ipc = performance.now() - before;
      return { search, click, ipc };
    });
    clicks.push(timing.click);
    searches.push(timing.search);
    ipc.push(timing.ipc);
    memories.push(await memory(owned.pid));
    tasks.push(...(await page.evaluate(() => window.__benchTasks)));
    const { profile: cpuProfile } = await cdp.send('Profiler.stop');
    await mkdir(dirname(output), { recursive: true });
    await writeFile(output.replace(/\.json$/, `-cpu-${sample}.json`), JSON.stringify(cpuProfile));
    // Exit only our owned app; its default close-to-tray policy must not leave the benchmark running.
    await page
      .evaluate(async () => {
        await window.__TAURI_INTERNALS__.invoke('set_close_behavior', { behavior: 'quit' });
        await window.__TAURI_INTERNALS__.invoke('plugin:window|close', { label: 'main' });
      })
      .catch(() => {});
    await Promise.race([new Promise((r) => owned.once('exit', r)), pause(5000)]);
    if (owned.exitCode === null) owned.kill();
    await browser.close().catch(() => {});
    await pause(1000);
  }
} finally {
  if (owned?.exitCode === null) owned.kill();
}
const distribution = (values) => {
  const a = [...values].sort((a, b) => a - b);
  return {
    samples: a.length,
    p50: a[Math.floor(a.length / 2)],
    p95: a[Math.min(a.length - 1, Math.ceil(a.length * 0.95) - 1)],
    max: a.at(-1),
  };
};
const report = {
  executable,
  profile,
  environment: { cpu: cpus()[0]?.model, logicalCores: cpus().length },
  scope:
    'Actual release Tauri executable + native SQLite IPC + WebView2; 100k catalogue unless RESONANCE_TRACKS overridden; process spawn to first Collections paint including CDP attachment and navigation; same isolated profile (first browser cache cold, subsequent warm); no fixture interception. Process-tree memory includes host and every descendant; summed working set double-counts shared pages, private working set does not.',
  startupToCollectionsMs: distribution(startup),
  favoriteClickToPaintMs: distribution(clicks),
  searchInputToPaintMs: distribution(searches),
  nativeQueryIpcMs: distribution(ipc),
  privateWorkingSetMiB: distribution(memories.map((m) => m.privateWorkingSetMiB)),
  processSnapshots: memories,
  longTasks: tasks,
  longTaskMs: distribution(tasks.map((t) => t.duration)),
  errors,
};
await writeFile(output, JSON.stringify(report, null, 2));
console.log(JSON.stringify(report, null, 2));
if (errors.length) process.exitCode = 1;
