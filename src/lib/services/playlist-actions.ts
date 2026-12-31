import { queue } from '$lib/playback/queue.svelte';
import { playlists, type Playlist } from '$lib/stores/playlists.svelte';
import { contextMenu } from '$lib/stores/contextMenu.svelte';
import { Pin, Play, Download, CornerDownRight, ListPlus, Trash2 } from 'lucide-svelte';
export function playlistMenu(event: MouseEvent, playlist: Playlist): void {
  contextMenu.open(event, [
    {
      label: playlist.pinned ? 'Unpin playlist' : 'Pin playlist',
      icon: Pin,
      action: () => playlists.pin(playlist.id),
    },
    { label: 'Play all', icon: Play, action: () => void queue.playPlaylist(playlist.id) },
    {
      label: 'Download playlist',
      icon: Download,
      action: () => void playlists.download(playlist.id),
    },
    {
      label: 'Queue Next',
      icon: CornerDownRight,
      action: () => void queue.playPlaylist(playlist.id, 'next'),
    },
    { label: 'Queue Last', icon: ListPlus, action: () => void queue.playPlaylist(playlist.id, 'last') },
    {
      label: 'Delete playlist',
      icon: Trash2,
      danger: true,
      action: () => playlists.remove(playlist.id),
    },
  ]);
}
export function playlistSummary(playlist: Playlist): string {
  const count = playlist.trackCount ?? playlist.tracks.length;
  return `${count} ${count === 1 ? 'track' : 'tracks'} · ${playlistDuration(playlist)}`;
}
function playlistDuration(playlist: Playlist): string {
  const seconds = Math.floor(
    playlist.totalDuration ??
      playlist.tracks.reduce((total, t) => total + Math.max(0, t.duration || 0), 0),
  );
  const hours = Math.floor(seconds / 3600),
    minutes = Math.floor((seconds % 3600) / 60);
  return hours
    ? `${hours}h ${minutes}m`
    : `${minutes}:${String(seconds % 60).padStart(2, '0')}`;
}
