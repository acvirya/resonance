export const PREBUFFER_COOLDOWN_MS = 5_000;

/** Only successful network preparations in this player session count. */
export class PreparationTiming {
  private readonly samples: number[] = [];

  record(milliseconds: number): void {
    this.samples.push(milliseconds);
    if (this.samples.length > 3) this.samples.shift();
  }

  get leadSeconds(): number {
    if (!this.samples.length) return 20;
    const total = this.samples.reduce((sum, value) => sum + value, 0);
    return Math.min(90, 10 + total / this.samples.length / 1000);
  }
}

/** Seeking to the end can leave a gap even when the last byte is buffered. */
export function hasFullAudio(audio: HTMLAudioElement): boolean {
  const { duration, buffered } = audio;
  return Number.isFinite(duration) && duration > 0 && buffered?.length === 1 &&
    buffered.start(0) === 0 && buffered.end(0) >= duration;
}
