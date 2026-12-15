import type { Track } from '$lib/types/music';

export const trackDetails = $state<{ track: Track | null }>({ track: null });
