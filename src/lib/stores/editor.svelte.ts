import type { Track } from '$lib/types/music';
export const editor = new (class {
  track = $state.raw<Track | null>(null);
})();
