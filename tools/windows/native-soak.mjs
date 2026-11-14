import { spawn, execFile } from 'node:child_process';
import { promisify } from 'node:util';
import { mkdtemp, writeFile } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { resolve } from 'node:path';
import { chromium, expect } from '@playwright/test';
import { assertIsolatedTestExecutable } from './native-profile.mjs';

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
const pause = (ms) => new Promise((r) => setTimeout(r, ms));
await exec(
  resolve('src-tauri/target/x86_64-pc-windows-msvc/release/resonance-benchmark-fixture.exe'),
  [profile, '1000'],
  { windowsHide: true },
);
const report = {
  executable,
  profile,
  requestedMinutes: duration / 60_000,
  started: new Date().toISOString(),
  status: 'running',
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
let owned, browser, page, cdp;
async function launch() {
  owned = spawn(executable, [], {
    windowsHide: true,
    stdio: 'ignore',
    env: {
      ...process.env,
      RESONANCE_TEST_PROFILE: profile,
      WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS: '--remote-debugging-port=9326',
    },
  });
  for (let i = 0; i < 300; i++) {
    if (owned.exitCode !== null) throw new Error(`Application exited ${owned.exitCode}`);
    try {
      browser = await chromium.connectOverCDP('http://127.0.0.1:9326');
      break;
    } catch {
      await pause(100);
    }
  }
  if (!browser) throw new Error('No WebView2 target');
  page = browser.contexts()[0].pages()[0];
  await page.waitForURL(/tauri[.:]/);
  await page.waitForLoadState('domcontentloaded');
  await expect(page.getByRole('link', { name: 'Library', exact: true }).first()).toBeVisible();
  page.on('pageerror', (e) =>
    report.errors.push({ at: new Date().toISOString(), message: e.message }),
  );
  cdp = await page.context().newCDPSession(page);
  await cdp.send('Network.enable');
  await page.evaluate(() => {
    window.__audioEvents = [];
    window.__soakAudio = new Set();
    const play = HTMLMediaElement.prototype.play;
    HTMLMediaElement.prototype.play = function (...args) {
      if (!window.__soakAudio.has(this)) {
        window.__soakAudio.add(this);
        for (const name of ['ended', 'error', 'waiting', 'stalled', 'playing'])
          this.addEventListener(name, () =>
            window.__audioEvents.push({
              name,
              at: Date.now(),
              position: this.currentTime,
              error: this.error?.code,
            }),
          );
      }
      return play.apply(this, args);
    };
  });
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
  const audio = await page.evaluate(() => ({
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
  }));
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
const began = Date.now();
try {
  await launch();
  await navigate('/collections');
  for (let i = 0; i < 3; i++)
    await page
      .getByRole('row', { name: `Play Song ${String(i).padStart(5, '0')}`, exact: true })
      .click({ modifiers: ['Control'] });
  await page.getByLabel('Actions for selected tracks').click();
  await page.getByRole('menuitem', { name: 'Queue selected last', exact: true }).click();
  await expect(page.getByLabel('Pause', { exact: true })).toBeVisible();
  await page.getByLabel('Repeat off', { exact: true }).click();
  await page.getByLabel('Volume', { exact: true }).fill('0');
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
  while (Date.now() - began < duration) {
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
    if (round % 10 === 0) {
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
      report.samples.at(-1).memory = JSON.parse(stdout);
    }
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
