import { spawn, execFile } from 'node:child_process';
import { promisify } from 'node:util';
import { mkdtemp, writeFile } from 'node:fs/promises';
import { createServer } from 'node:net';
import { tmpdir } from 'node:os';
import { resolve } from 'node:path';
import { chromium, expect } from '@playwright/test';
import { assertIsolatedTestExecutable } from './native-profile.mjs';
import { installAudioProbe } from './audio-probe.mjs';
import { installDetachedSoak } from './detached-soak.mjs';

// Real installed WebView2 + SQLite + HTTP audio, with an isolated catalogue/profile.
// Connectivity events are controlled signals; this does not suspend Windows or
// switch physical audio devices. Those require a disposable Windows machine.
const exec = promisify(execFile);
const executable = resolve(
  process.argv[2] ?? 'src-tauri/target/x86_64-pc-windows-msvc/release/tauri-app.exe',
);
await assertIsolatedTestExecutable(executable);
const profile = await mkdtemp(resolve(tmpdir(), 'resonance-native-soak-'));
const reportPath = resolve(process.env.RESONANCE_REPORT ?? '.svelte-kit/native-soak.json');
const duration = Number(process.env.RESONANCE_SOAK_MINUTES ?? 120) * 60_000;
const detached = process.env.RESONANCE_SOAK_MODE === 'memory';
const sampleInterval = Number(process.env.RESONANCE_SOAK_SAMPLE_SECONDS ?? 30) * 1000;
if (
  !Number.isFinite(duration) ||
  duration < 10_000 ||
  !Number.isFinite(sampleInterval) ||
  sampleInterval < 5000
) {
  throw new Error('Soak requires at least 10 seconds and a sample interval of 5 seconds or longer');
}
const pause = (ms) => new Promise((r) => setTimeout(r, ms));
const listener = createServer();
const debugPort = await new Promise((resolve, reject) => {
  listener.once('error', reject);
  listener.listen(detached ? 0 : 9326, '127.0.0.1', () => {
    const port = listener.address().port;
    listener.close((error) => (error ? reject(error) : resolve(port)));
  });
});
const debugEndpoint = `http://127.0.0.1:${debugPort}`;
await exec(
  resolve(
    process.env.RESONANCE_SOAK_FIXTURE ??
      'src-tauri/target/x86_64-pc-windows-msvc/release/resonance-benchmark-fixture.exe',
  ),
  [profile, '1000'],
  { windowsHide: true },
);
const report = {
  executable,
  profile,
  requestedMinutes: duration / 60_000,
  started: new Date().toISOString(),
  status: 'running',
  mode: detached ? 'detached-memory' : 'restart-recovery',
  checks: [],
  samples: [],
  errors: [],
  audioEvents: [],
  limits: [
    'controlled navigator connectivity signals, not OS network disconnection',
    'seeded immutable WAV assets, not a sustained YouTube CDN run',
    'sleep/resume, hardware audio switching and physical media keys require a disposable Windows environment',
  ],
};
let owned, browser, page;
async function attach() {
  browser = await chromium.connectOverCDP(debugEndpoint, { timeout: 5000 });
  const context = browser.contexts()[0];
  page = context.pages()[0] ?? (await context.waitForEvent('page', { timeout: 5000 }));
}
async function launch() {
  owned = spawn(executable, [], {
    windowsHide: true,
    stdio: 'ignore',
    env: {
      ...process.env,
      RESONANCE_TEST_PROFILE: profile,
      WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS: `--remote-debugging-port=${debugPort}`,
    },
  });
  for (let i = 0; i < 300; i++) {
    if (owned.exitCode !== null) throw new Error(`Application exited ${owned.exitCode}`);
    try {
      await attach();
      break;
    } catch {
      await browser?.close().catch(() => {});
      browser = undefined;
      await pause(100);
    }
  }
  if (!browser) throw new Error('No WebView2 target');
  await page.waitForURL(/tauri[.:]/);
  await page.waitForLoadState('domcontentloaded');
  await expect(page.getByRole('link', { name: 'Library', exact: true }).first()).toBeVisible();
  page.on('pageerror', (e) =>
    report.errors.push({ at: new Date().toISOString(), message: e.message }),
  );
  await page.evaluate(installAudioProbe);
}
async function navigate(path) {
  await page.evaluate((path) => {
    const link = document.createElement('a');
    link.href = path;
    document.body.append(link);
    link.click();
    link.remove();
  }, path);
  await page.waitForURL(`**${path}`);
}
async function sample() {
  // Ended -> next-source IPC is asynchronous; sampling during that transition
  // must not mistake a few milliseconds of normal handover for a stuck player.
  await expect
    .poll(() => page.evaluate(() => [...window.__soakAudio].some((a) => a.src && !a.paused)), {
      timeout: 10000,
    })
    .toBe(true);
  const audio = await page.evaluate(() => {
    window.__pruneSoakAudio();
    return {
      events: window.__audioEvents.splice(0),
      tracks: [...window.__soakAudio]
        .filter((a) => a.src)
        .map((a) => ({
          position: a.currentTime,
          paused: a.paused,
          ended: a.ended,
          readyState: a.readyState,
          error: a.error?.code,
        })),
      title: document.querySelector('[aria-label="Music player"]')?.textContent,
    };
  });
  report.audioEvents.push(...audio.events);
  report.samples.push({
    at: new Date().toISOString(),
    audio: audio.tracks,
    title: audio.title,
    pid: owned.pid,
  });
  if (audio.tracks.every((a) => a.paused)) throw new Error('Playback unexpectedly paused');
  if (audio.tracks.some((a) => a.error)) throw new Error('Audio element entered an error state');
  await writeFile(reportPath, JSON.stringify(report, null, 2));
}

async function processMemory() {
  const { stdout } = await exec(
    'powershell.exe',
    [
      '-NoProfile',
      '-File',
      resolve('tools/windows/process-tree.ps1'),
      '-RootProcessId',
      String(owned.pid),
    ],
    { windowsHide: true },
  );
  const memory = JSON.parse(stdout);
  if (
    !memory.processes.some((process) => process.pid === owned.pid) ||
    !memory.processes.some((process) => process.name.toLowerCase() === 'msedgewebview2.exe')
  )
    throw new Error('Process-tree sample must include the app and WebView2');
  return memory;
}

async function soakWithoutDebugger(routes) {
  await page.evaluate(installDetachedSoak, { routes, intervalMs: sampleInterval });
  await browser.close();
  browser = page = undefined;
  const started = Date.now();
  report.attachedDuringMeasurement = false;
  for (;;) {
    const memory = await processMemory();
    report.samples.push({ at: new Date().toISOString(), pid: owned.pid, memory });
    await writeFile(reportPath, JSON.stringify(report, null, 2));
    console.log(
      JSON.stringify({
        samples: report.samples.length,
        pid: owned.pid,
        minutes: (Date.now() - started) / 60_000,
        privateCommitMiB: memory.privateCommitMiB,
      }),
    );
    const remaining = duration - (Date.now() - started);
    if (remaining <= 0) break;
    await pause(Math.min(sampleInterval, remaining));
  }
  report.detachedMinutes = (Date.now() - started) / 60_000;
  await attach();
  report.activity = await page.evaluate(() => window.__finishDetachedSoak());
  const {
    errors,
    navigationFailures,
    progressObservations,
    lastProgressAt,
    rounds,
    longestProgressGapMs,
  } = report.activity;
  if (
    errors.length ||
    navigationFailures ||
    progressObservations < 2 ||
    Date.now() - lastProgressAt > 20_000 ||
    longestProgressGapMs > 20_000 ||
    (duration >= sampleInterval && !rounds)
  )
    throw new Error(`WebView workload failed while detached: ${JSON.stringify(report.activity)}`);
  await sample();
  report.checks.push(
    'Playback and route cycling continued while memory was sampled without an active CDP connection',
  );
}
const began = Date.now();
try {
  await launch();
  await navigate('/collections');
  await page.getByLabel('Volume', { exact: true }).fill('0');
  for (let i = 0; i < 3; i++)
    await page
      .getByRole('row', { name: `Play Song ${String(i).padStart(5, '0')}`, exact: true })
      .click({ modifiers: ['Control'] });
  await page.getByRole('row', { name: 'Play Song 00000', exact: true }).click({ button: 'right' });
  await page.getByRole('menuitem', { name: 'Queue selected last', exact: true }).click();
  await expect(page.getByLabel('Pause', { exact: true })).toBeVisible();
  await page.getByLabel('Repeat off', { exact: true }).click();
  report.checks.push(
    'Three distinct queue entries play real immutable WAVs via native loopback HTTP; repeat queue enabled',
  );
  const routes = [
    '/',
    '/explore',
    '/library',
    '/collections',
    '/favorites',
    '/playlists',
    '/downloads',
    '/settings',
  ];
  let round = 0,
    restarted = false;
  if (detached) await soakWithoutDebugger(routes);
  while (!detached && Date.now() - began < duration) {
    await navigate(routes[round % routes.length]);
    if (round % 8 === 3) {
      // Deliver the same connectivity events consumed by the app without cutting
      // loopback HTTP, which remains reachable when Windows is actually offline.
      await page.evaluate(() => {
        Object.defineProperty(navigator, 'onLine', { configurable: true, value: false });
        window.dispatchEvent(new Event('offline'));
      });
      report.checks.push(`offline signal ${round}`);
    }
    if (round % 8 === 5)
      await page.evaluate(() => {
        Object.defineProperty(navigator, 'onLine', { configurable: true, value: true });
        window.dispatchEvent(new Event('online'));
      });
    await pause(30_000);
    await sample();
    if (round % 10 === 0) report.samples.at(-1).memory = await processMemory();
    if (!restarted && Date.now() - began > duration / 2) {
      owned.kill();
      await pause(2000);
      await browser.close().catch(() => {});
      browser = undefined;
      await launch();
      await expect(page.getByLabel('Play', { exact: true })).toBeVisible();
      await page.getByLabel('Play', { exact: true }).click();
      await expect(page.getByLabel('Pause', { exact: true })).toBeVisible();
      report.checks.push(
        'Forced process termination recovered queue, current track, volume and repeat; explicit Play resumed',
      );
      restarted = true;
    }
    round++;
    console.log(
      JSON.stringify({
        minutes: (Date.now() - began) / 60_000,
        round,
        pid: owned.pid,
        events: report.audioEvents.length,
      }),
    );
  }
  if (report.errors.length) throw new Error('WebView reported unexpected JavaScript errors');
  report.status = 'passed';
} catch (error) {
  report.status = 'failed';
  report.errors.push({ at: new Date().toISOString(), message: String(error) });
  process.exitCode = 1;
} finally {
  report.elapsedMinutes = (Date.now() - began) / 60_000;
  report.finished = new Date().toISOString();
  if (page)
    await page
      .evaluate(async () => {
        await window.__TAURI_INTERNALS__.invoke('set_close_behavior', { behavior: 'quit' });
        await window.__TAURI_INTERNALS__.invoke('plugin:window|close', { label: 'main' });
      })
      .catch(() => {});
  if (owned?.exitCode === null) owned.kill();
  await browser?.close().catch(() => {});
  await writeFile(reportPath, JSON.stringify(report, null, 2));
  console.log(
    JSON.stringify({
      status: report.status,
      elapsedMinutes: report.elapsedMinutes,
      errors: report.errors,
      reportPath,
    }),
  );
}
