import { spawn } from 'node:child_process';
import { mkdir, mkdtemp, writeFile } from 'node:fs/promises';
import { createServer } from 'node:net';
import { tmpdir } from 'node:os';
import { dirname, join, resolve } from 'node:path';
import { chromium, expect } from '@playwright/test';
import { assertIsolatedTestExecutable } from './native-profile.mjs';
import { installAudioProbe } from './audio-probe.mjs';

if (!process.argv[2]) throw new Error('Pass the installed test-tools executable');
const executable = resolve(process.argv[2]);
await assertIsolatedTestExecutable(executable);
const wait = (ms) => new Promise((done) => setTimeout(done, ms));
const profile = await mkdtemp(join(tmpdir(), 'resonance-stage4-smoke-'));
const listener = createServer();
const port = await new Promise((resolve, reject) => {
  listener.once('error', reject);
  listener.listen(0, '127.0.0.1', () => {
    const port = listener.address().port;
    listener.close((error) => (error ? reject(error) : resolve(port)));
  });
});
const url = `http://127.0.0.1:${port}`;
const reportPath = resolve(
  process.env.RESONANCE_REPORT ?? '.svelte-kit/windows-installed-smoke.json',
);
await mkdir(dirname(reportPath), { recursive: true });
const track = {
  id: 'youtube:jNQXAC9IVRw',
  youtubeId: 'jNQXAC9IVRw',
  title: 'Me at the zoo',
  rawTitle: 'Me at the zoo',
  duration: 19,
  source: 'youtube',
};
const report = { executable, profile, checks: [], errors: [] };
let app, browser, page;
async function launch() {
  app = spawn(executable, [], {
    windowsHide: true,
    stdio: 'ignore',
    env: {
      ...process.env,
      RESONANCE_TEST_PROFILE: profile,
      WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS: `--remote-debugging-port=${port}`,
    },
  });
  const deadline = Date.now() + 30000;
  while (!browser && Date.now() < deadline && app.exitCode === null) {
    try {
      browser = await chromium.connectOverCDP(url, { timeout: 2000 });
    } catch {
      await wait(250);
    }
  }
  if (!browser) throw new Error('Installed WebView2 unavailable');
  const context = browser.contexts()[0];
  page = context.pages()[0] ?? (await context.waitForEvent('page', { timeout: 5000 }));
  await page.waitForURL(/tauri[.:]/, { timeout: 5000 });
  await expect(page.getByRole('link', { name: 'Library', exact: true }).first()).toBeVisible();
  page.on('pageerror', (error) => report.errors.push(error.message));
}
async function close() {
  await page
    ?.evaluate(async () => {
      await window.__TAURI_INTERNALS__.invoke('set_close_behavior', { behavior: 'quit' });
      await window.__TAURI_INTERNALS__.invoke('plugin:window|close', { label: 'main' });
    })
    .catch(() => {});
  await expect.poll(() => app.exitCode, { timeout: 5000 }).toBe(0);
  await browser?.close().catch(() => {});
  browser = page = undefined;
}
async function navigate(path) {
  await page.evaluate((path) => {
    const link = document.createElement('a');
    link.href = path;
    document.body.append(link);
    link.click();
    link.remove();
  }, path);
  await page.waitForURL((url) => url.pathname + url.search === path);
}
async function check(name, run) {
  const start = Date.now();
  let result;
  try {
    result = { name, passed: true, detail: await run() };
  } catch (error) {
    result = { name, passed: false, error: String(error) };
  }
  const current = { ...result, elapsedMs: Date.now() - start };
  report.checks.push(current);
  console.log(JSON.stringify(current));
  await writeFile(reportPath, JSON.stringify(report, null, 2));
}

try {
  await check('startup of installed application', launch);
  if (!page) throw new Error('Startup failed');
  await check('bundled tool diagnostics', async () => {
    const diagnostics = await page.evaluate(async () => {
      const tools = await window.__TAURI_INTERNALS__.invoke('online_status');
      const { shortcutErrors } = await window.__TAURI_INTERNALS__.invoke('desktop_status');
      return { tools, shortcuts: shortcutErrors };
    });
    for (const name of ['ytDlp', 'ffmpeg', 'newpipe'])
      expect(diagnostics.tools[name]?.Ok, `Bundled ${name}`).toBeTruthy();
    return diagnostics;
  });
  await check('Explore live YouTube search through the UI', async () => {
    await navigate('/explore');
    await page.getByRole('searchbox', { name: 'Search online' }).fill('Me at the zoo jawed');
    await page.getByRole('button', { name: 'Search', exact: true }).click();
    await expect(page.getByRole('row', { name: /^Play / }).first()).toBeVisible({ timeout: 60000 });
    return { visibleRows: await page.getByRole('row', { name: /^Play / }).count() };
  });
  await check('live playback decoded in WebView2 with cache disabled', async () => {
    await navigate('/settings');
    await page.getByRole('checkbox', { name: 'Enable online audio cache' }).uncheck();
    await page.getByLabel('Volume', { exact: true }).first().fill('0');
    await page.evaluate(installAudioProbe);
    await page.evaluate(
      (track) =>
        window.__TAURI_INTERNALS__.invoke('library_action', {
          track,
          action: 'add',
        }),
      track,
    );
    await navigate('/collections');
    await page.getByRole('row', { name: `Play ${track.title}`, exact: true }).click();
    const time = () =>
      page.evaluate(() =>
        Math.max(
          0,
          ...[...window.__soakAudio]
            .filter((audio) => !audio.paused && !audio.error)
            .map((audio) => audio.currentTime),
        ),
      );
    await expect.poll(time, { timeout: 60_000 }).toBeGreaterThan(1);
    const decodedSeconds = await time();
    await page.getByRole('button', { name: 'Pause', exact: true }).click();
    return { decodedSeconds };
  });
  await check('download UI publishes a native offline asset', async () => {
    await navigate('/collections');
    const actions = () =>
      page.getByRole('button', { name: `Actions for ${track.title}`, exact: true });
    await actions().click();
    await page.getByRole('menuitem', { name: `Download ${track.title}`, exact: true }).click();
    await navigate('/downloads?tab=history');
    await expect(page.getByRole('button', { name: `Delete download ${track.title}` })).toBeEnabled({
      timeout: 110_000,
    });
    await page.getByRole('tab', { name: 'Downloaded', exact: true }).click();
    await expect(actions()).toBeVisible();
    return { status: 'completed', track: track.youtubeId };
  });
  await check('restart restores download history, queue and offline playback', async () => {
    await close();
    await launch();
    await page.evaluate(installAudioProbe);
    const footer = page.locator('footer');
    await expect(footer.getByText(track.title, { exact: true })).toBeVisible();
    await expect(footer.getByLabel('Play', { exact: true })).toBeVisible();
    await navigate('/downloads?tab=history');
    await expect(
      page.getByRole('button', { name: `Delete download ${track.title}` }),
    ).toBeEnabled();
    await page.evaluate(() => {
      Object.defineProperty(navigator, 'onLine', { value: false, configurable: true });
      window.dispatchEvent(new Event('offline'));
    });
    await footer.getByLabel('Play', { exact: true }).click();
    await expect
      .poll(
        () =>
          page.evaluate(() =>
            [...window.__soakAudio].some(
              (audio) => audio.currentTime > 1 && !audio.paused && !audio.error,
            ),
          ),
        { timeout: 15000 },
      )
      .toBe(true);
    await footer.getByLabel('Pause', { exact: true }).click();
  });
} finally {
  if (page) await close().catch(() => {});
  if (app?.exitCode === null) app.kill();
  await browser?.close().catch(() => {});
  await writeFile(reportPath, JSON.stringify(report, null, 2));
}
if (report.checks.some((step) => !step.passed) || report.errors.length) process.exitCode = 1;
