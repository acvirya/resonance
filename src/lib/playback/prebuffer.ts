export function prebufferCooldownMs(): number {
  return 10_000 + Math.floor(Math.random() * 2001);
}

export type PreparationStatus = 'idle' | 'pending' | 'ready' | 'failed';

export function reservationSeconds(enabled: boolean, remaining: number, status: PreparationStatus): number {
  if (enabled && (status === 'idle' || status === 'pending')) return 30;
  return remaining >= 0 && remaining <= 30 ? 30 : 0;
}

/** Seeking to the end can leave a gap even when the last byte is buffered. */
export function hasFullAudio(audio: HTMLAudioElement): boolean {
  const { duration, buffered } = audio;
  return Number.isFinite(duration) && duration > 0 && buffered?.length === 1 &&
    buffered.start(0) === 0 && buffered.end(0) >= duration;
}
