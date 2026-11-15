/** Self-contained so Playwright can serialize this into the WebView. */
export function installAudioProbe() {
  const active = /** @type {Set<HTMLMediaElement>} */ (new Set());
  const observed = new WeakSet();
  const prune = () => {
    for (const audio of active) if (!audio.getAttribute('src')) active.delete(audio);
  };
  const probe = Object.assign(window, {
    __audioEvents:
      /** @type {{name: string, at: number, position: number, error?: number}[]} */ ([]),
    __soakAudio: active,
    __pruneSoakAudio: prune,
  });
  const play = HTMLMediaElement.prototype.play;
  HTMLMediaElement.prototype.play = function () {
    prune();
    active.add(this);
    if (!observed.has(this)) {
      observed.add(this);
      for (const name of ['ended', 'error', 'waiting', 'stalled', 'playing'])
        this.addEventListener(name, () =>
          probe.__audioEvents.push({
            name,
            at: Date.now(),
            position: this.currentTime,
            error: this.error?.code,
          }),
        );
    }
    return play.call(this);
  };
}
