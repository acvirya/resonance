import { execFile, execFileSync, spawn } from 'node:child_process';
import { mkdir, mkdtemp, writeFile } from 'node:fs/promises';
import { createServer } from 'node:net';
import { tmpdir } from 'node:os';
import { dirname, join, resolve } from 'node:path';
import { promisify } from 'node:util';
import { fileURLToPath } from 'node:url';
import { chromium, expect } from '@playwright/test';
import { assertIsolatedTestExecutable } from './native-profile.mjs';

const [executable, fixture, output = '.svelte-kit/windows-recommendation-pilot.json', mode] =
  process.argv.slice(2);
if (!executable || !fixture)
  throw new Error('Pass the installed test-tools executable and the benchmark fixture executable');
if (mode && !['--gpu', '--gpu-fallback'].includes(mode))
  throw new Error('Expected --gpu or --gpu-fallback');
const backend = mode === '--gpu' ? 'CUDA FP16' : 'CPU FP32';
await assertIsolatedTestExecutable(executable);
const profile = await mkdtemp(join(tmpdir(), 'resonance-recommendation-'));
execFileSync(resolve(fixture), [profile, '6', '--recommendation'], { windowsHide: true });
const listener = createServer();
const port = await new Promise((done, reject) => {
  listener.once('error', reject);
  listener.listen(0, '127.0.0.1', () => {
    const port = listener.address().port;
    listener.close((error) => (error ? reject(error) : done(port)));
  });
});
const report = { executable: resolve(executable), profile, errors: [] };
const processTree = fileURLToPath(new URL('./process-tree.ps1', import.meta.url));
await mkdir(dirname(resolve(output)), { recursive: true });
const started = performance.now();
const app = spawn(resolve(executable), [], {
  windowsHide: true,
  stdio: 'ignore',
  env: {
    ...process.env,
    RESONANCE_TEST_PROFILE: profile,
    RESONANCE_MERT_PACKAGE: '',
    WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS: `--remote-debugging-port=${port}`,
  },
});
let browser, page;
let status;
const readMemory = async () => {
  const { stdout } = await promisify(execFile)('powershell.exe', [
    '-NoProfile', '-File', processTree, '-RootProcessId', String(app.pid),
  ], { timeout: 7_500, windowsHide: true });
  return JSON.parse(stdout);
};
try {
  await expect
    .poll(
      async () => {
        browser ??= await chromium
          .connectOverCDP(`http://127.0.0.1:${port}`, { timeout: 1_000 })
          .catch(() => null);
        return Boolean(browser);
      },
      { timeout: 30_000 },
    )
    .toBe(true);
  const context = browser.contexts()[0];
  page = context.pages()[0] ?? (await context.waitForEvent('page'));
  page.on('pageerror', (error) => report.errors.push(error.message));
  await expect(page.getByRole('link', { name: 'Library', exact: true }).first()).toBeVisible();
  report.startupMs = Math.round(performance.now() - started);
  const invoke = (command, args) =>
    page.evaluate(
      ([command, args]) => window.__TAURI_INTERNALS__.invoke(command, args),
      [command, args],
    );
  status = () => invoke('recommendation_extraction_status', { offset: 0 });
  await expect.poll(async () => (await status()).counts.ready, { timeout: 10_000 }).toBe(6);
  expect((await status()).available).toBe(true);
  expect((await status()).counts.running).toBe(0);
  const tagging = (await status()).taggingAvailable;
  const sampleId = '00000000000';
  expect(await invoke('recommendation_track_details', { youtubeId: sampleId })).toBeNull();

  await page.evaluate(() => {
    Object.defineProperty(navigator, 'onLine', { configurable: true, value: false });
    window.dispatchEvent(new Event('offline'));
  });
  const go = async (url) => {
    await page.evaluate((url) => {
      const link = Object.assign(document.createElement('a'), { href: url });
      document.body.append(link);
      link.click();
      link.remove();
    }, url);
    await page.waitForURL((path) => path.pathname === url);
  };
  await go('/settings');
  await page.getByRole('button', { name: 'Recommendation System' }).click();
  expect((await invoke('recommendation_settings')).preferGpu).toBe(true);
  const gpu = page.getByRole('checkbox', { name: 'Use GPU for extraction' });
  await expect(gpu).toBeEnabled();
  await expect(gpu).toBeChecked();
  if (!mode) {
    await gpu.click();
    await expect(gpu).not.toBeChecked();
  }
  const offline = page.getByRole('switch', { name: 'Enable Offline Recommendations' });
  await offline.click();
  await page.getByRole('button', { name: 'Use existing data' }).click();
  await expect(offline).toBeChecked();
  const extraction = page.getByRole('switch', { name: 'Enable Audio Extraction' });
  await extraction.click();
  await page.getByRole('button', { name: 'Enable extraction', exact: true }).click();
  await expect(extraction).toBeChecked();
  // Exercise the manual drain after a cancellation has deferred the schedule.
  await invoke('recommendation_extraction_action', { action: { kind: 'cancel' } });
  const extract = performance.now();
  await page.getByRole('button', { name: 'Run now', exact: true }).click();
  await expect
    .poll(async () => (await status()).worker.completedChunks, { timeout: 20_000 })
    .toBeGreaterThan(0);
  const extractionMemory = readMemory().catch((error) => ({ error: error.message }));
  await expect
    .poll(async () => (await status()).counts.extracted, { timeout: 120_000, intervals: [500] })
    .toBe(6);
  report.extraction = {
    audioSeconds: 72,
    elapsedMs: Math.round(performance.now() - extract),
    status: await status(),
  };
  expect(report.extraction.status.worker.backend).toBe(backend);
  expect(report.extraction.status.worker.gpuFallback).toBe(mode === '--gpu-fallback');
  const details = await invoke('recommendation_track_details', { youtubeId: sampleId });
  expect(details.arousal).toBeGreaterThanOrEqual(1);
  expect(details.arousal).toBeLessThanOrEqual(9);
  expect(['unknown', 'instrumental', 'present']).toContain(details.vocalPresence);
  if (tagging) {
    report.tags = details.tags;
    expect(report.tags).toEqual({ genres: expect.any(Array), moods: expect.any(Array) });
    for (const tag of [...report.tags.genres, ...report.tags.moods]) {
      expect(tag.label).toBeTruthy();
      expect(['primary', 'secondary']).toContain(tag.tier);
    }
  }
  if (mode === '--gpu-fallback')
    await expect(page.getByText('CUDA initialization failed.', { exact: false })).toBeVisible();
  report.processTreeDuringExtraction = await extractionMemory;
  report.ranking = await page.evaluate(async () => {
    const values = [];
    let response;
    for (let i = 0; i < 25; i++) {
      const start = performance.now();
      response = await window.__TAURI_INTERNALS__.invoke('recommendation_local', {
        seed: '00000000000',
        excluded: [],
        online: false,
      });
      values.push(performance.now() - start);
    }
    values.sort((a, b) => a - b);
    return { p50Ms: values[12], p95Ms: values[23], candidates: response.tracks.length };
  });
  expect(report.ranking.candidates).toBeGreaterThan(0);
  const click = performance.now();
  const benchmark = invoke('recommendation_benchmark');
  benchmark.catch(() => {});
  await go('/collections');
  const track = page.getByRole('row', { name: 'Play Song 00000', exact: true });
  await expect(track).toBeVisible();
  report.navigationUnderLoadMs = Math.round(performance.now() - click);
  await track.dblclick();
  await expect(page.getByRole('button', { name: 'Pause', exact: true }).first()).toBeVisible({
    timeout: 15_000,
  });
  await page.getByRole('button', { name: 'Toggle Queue' }).first().click();
  await page.getByRole('button', { name: 'Offline', exact: true }).click();
  const suggestion = page.getByRole('button', { name: /^Play Song .* from Up Next$/ }).first();
  await expect(suggestion).toBeVisible();
  const title = (await suggestion.getAttribute('aria-label')).replace(/^Play | from Up Next$/g, '');
  await suggestion.press('Enter');
  await expect(page.locator('footer').getByText(title, { exact: true })).toBeVisible();
  report.benchmark = await benchmark;
  expect(report.benchmark.backend).toBe(backend);
  expect(report.benchmark.samples.length).toBeGreaterThan(0);
  expect(report.errors).toEqual([]);
} catch (error) {
  report.failure = error.message;
  report.lastStatus = await status?.().catch(() => null);
  throw error;
} finally {
  if (page)
    await page
      .evaluate(async () => {
        await window.__TAURI_INTERNALS__.invoke('set_close_behavior', { behavior: 'quit' });
        await window.__TAURI_INTERNALS__.invoke('plugin:window|close', { label: 'main' });
      })
      .catch(() => {});
  await browser?.close().catch(() => {});
  if (app.exitCode === null) app.kill();
  await writeFile(resolve(output), JSON.stringify(report, null, 2));
  console.log(JSON.stringify(report));
}
