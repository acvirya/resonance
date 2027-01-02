export function prebufferCooldownMs(): number {
  return 10_000 + Math.floor(Math.random() * 2001);
}

export function reservationSeconds(mode: Prebuffer['mode'], remaining: number, lead: number, ready: boolean): number {
  if (mode === 'full') return ready ? 0 : 30;
  if (remaining <= 0 || remaining > lead + 30) return 0;
  // The range decoder can still need the tail at handoff.
  if (remaining <= 30 || remaining > lead || !ready) return 30;
  return 0;
}

export type Prebuffer = {
  mode: 'range' | 'full';
  minKiB: number;
  maxKiB: number;
};

export const defaultPrebuffer: Prebuffer = { mode: 'range', minKiB: 256, maxKiB: 1024 };
export const MIN_BUFFER_KIB = 64;
export const MAX_BUFFER_KIB = 4096;

export function isPrebuffer(value: unknown): value is Prebuffer {
  if (!value || typeof value !== 'object') return false;
  const { mode, minKiB, maxKiB } = value as Prebuffer;
  return (mode === 'range' || mode === 'full') &&
    Number.isInteger(minKiB) && Number.isInteger(maxKiB) &&
    minKiB >= MIN_BUFFER_KIB && minKiB <= maxKiB && maxKiB <= MAX_BUFFER_KIB;
}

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
