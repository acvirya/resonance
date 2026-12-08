import type { Track } from '$lib/types/music';

export const listeningStats = $state<{ track: Track | null }>({ track: null });
