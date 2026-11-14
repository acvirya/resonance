/** Self-contained so Playwright can serialize this into the WebView. */
export function installAudioProbe() {
  window.__audioEvents = [];
  const active = new Set();
  const observed = new WeakSet();
  window.__soakAudio = active;
  const prune = () => {
    for (const audio of active) if (!audio.getAttribute('src')) active.delete(audio);
  };
  window.__pruneSoakAudio = prune;
  const play = HTMLMediaElement.prototype.play;
  HTMLMediaElement.prototype.play = function (...args) {
    prune();
    active.add(this);
    if (!observed.has(this)) {
      observed.add(this);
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
}
