/** Runs inside WebView2 while the automation connection is closed. */
export function installDetachedSoak({ routes, intervalMs }) {
  const result = {
    rounds: 0,
    navigationFailures: 0,
    offlineSignals: 0,
    onlineSignals: 0,
    progressObservations: 0,
    lastProgressAt: Date.now(),
    longestProgressGapMs: 0,
    audioEvents: {},
    errors: [],
  };
  let expectedPath;
  let previous;
  let previousPosition;
  const recordError = (message) => {
    if (result.errors.length < 20) result.errors.push(String(message));
  };
  const onError = (event) => recordError(event.message);
  const onRejection = (event) => recordError(event.reason);
  window.addEventListener('error', onError);
  window.addEventListener('unhandledrejection', onRejection);

  function observe() {
    window.__pruneSoakAudio();
    for (const event of window.__audioEvents.splice(0)) {
      result.audioEvents[event.name] = (result.audioEvents[event.name] ?? 0) + 1;
      if (event.name === 'error') recordError(`Media error ${event.error}`);
    }
    const playing = [...window.__soakAudio].find((audio) => audio.src && !audio.paused);
    if (playing && (playing !== previous || playing.currentTime !== previousPosition)) {
      const now = Date.now();
      result.progressObservations++;
      result.longestProgressGapMs = Math.max(
        result.longestProgressGapMs,
        now - result.lastProgressAt,
      );
      result.lastProgressAt = now;
    }
    previous = playing;
    previousPosition = playing?.currentTime;
  }

  function checkRoute() {
    if (expectedPath && location.pathname !== expectedPath) result.navigationFailures++;
  }

  function tick() {
    observe();
    checkRoute();
    const step = result.rounds++ % routes.length;
    if (step === 3 || step === 5) {
      const online = step === 5;
      Object.defineProperty(navigator, 'onLine', { configurable: true, value: online });
      window.dispatchEvent(new Event(online ? 'online' : 'offline'));
      if (online) result.onlineSignals++;
      else result.offlineSignals++;
    }
    expectedPath = routes[step];
    const link = document.createElement('a');
    link.href = expectedPath;
    document.body.append(link);
    link.click();
    link.remove();
  }

  const sampling = setInterval(observe, Math.min(5000, intervalMs));
  // Wait one interval before navigating so the automation can detach first.
  const navigating = setInterval(tick, intervalMs);
  window.__finishDetachedSoak = () => {
    clearInterval(sampling);
    clearInterval(navigating);
    window.removeEventListener('error', onError);
    window.removeEventListener('unhandledrejection', onRejection);
    delete window.__finishDetachedSoak;
    observe();
    return result;
  };
}
