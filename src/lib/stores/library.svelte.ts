import { SvelteSet } from 'svelte/reactivity';
import type { Track } from '$lib/types/music';

export type SortField = 'title' | 'artist' | 'album' | 'duration' | 'dateAdded';
export type SortOrder = 'asc' | 'desc';

const collator = new Intl.Collator('id', { sensitivity: 'base', numeric: true });

// Nilai kosong tetap di bawah saat ascending maupun descending.
function compareText(
  left: string | null | undefined,
  right: string | null | undefined,
  direction: number,
): number {
  const a = left?.trim() ?? '';
  const b = right?.trim() ?? '';

  if (!a) return b ? 1 : 0;
  if (!b) return -1;
  return collator.compare(a, b) * direction;
}

function finiteNumber(value: unknown): number | null {
  return typeof value === 'number' && Number.isFinite(value) ? value : null;
}

function compareNumber(left: number | null, right: number | null, direction: number): number {
  if (left === null) return right === null ? 0 : 1;
  if (right === null) return -1;
  return (left - right) * direction;
}

// Menerima Date, ISO 8601, epoch seconds maupun epoch milliseconds.
// Gunakan ISO 8601 atau timestamp dari scanner; angka kecil yang tidak
// merepresentasikan tanggal tidak seharusnya dipakai sebagai dateAdded.
function dateValue(value: unknown): number | null {
  if (value instanceof Date) return finiteNumber(value.getTime());

  if (typeof value === 'number') {
    if (!Number.isFinite(value)) return null;
    return Math.abs(value) < 1e11 ? value * 1000 : value;
  }

  if (typeof value !== 'string') return null;
  const text = value.trim();
  if (!text) return null;

  // Hanya parse numeric-string sebagai epoch jika memang seluruhnya angka.
  if (/^-?\d+(?:\.\d+)?$/.test(text)) {
    return dateValue(Number(text));
  }

  const parsed = Date.parse(text);
  return Number.isFinite(parsed) ? parsed : null;
}

// Track lokal yang overlap di dua hasil scan hanya tampil sekali.
// Backend sebaiknya menghasilkan ID stabil dan unik berdasarkan path file.
function trackKey(track: Track): string {
  const path = typeof track.filePath === 'string' ? track.filePath.trim() : '';
  return path ? `${track.source}\u0000${path}` : `${track.source}\u0000id:${track.id}`;
}

export class LibraryStore {
  // Master data; track dianggap immutable dan daftar selalu diganti melalui action.
  tracks = $state.raw<Track[]>([]);
  scannedFolders = $state.raw<string[]>([]);
  searchQuery = $state('');
  sortField = $state<SortField>('title');
  sortOrder = $state<SortOrder>('asc');

  // Favorit hanya di memori. SvelteSet sudah reaktif.
  readonly favoriteIds = new SvelteSet<string>();

  // Hasil scan masing-masing folder. Map ini tidak perlu reaktif karena
  // setiap perubahan diakhiri dengan penggantian this.tracks.
  private readonly tracksByFolder = new Map<string, Track[]>();

  filteredTracks = $derived.by(() => {
    const query = this.searchQuery.trim().toLocaleLowerCase('id');
    const direction = this.sortOrder === 'asc' ? 1 : -1;
    const field = this.sortField;

    const result = query
      ? this.tracks.filter((track) =>
          [track.title, track.artist, track.album].some((value) =>
            (value ?? '').toLocaleLowerCase('id').includes(query),
          ),
        )
      : [...this.tracks];

    return result.sort((a, b) => {
      let comparison = 0;
      switch (field) {
        case 'title':
          comparison = compareText(a.title, b.title, direction);
          break;
        case 'artist':
          comparison = compareText(a.artist, b.artist, direction);
          break;
        case 'album':
          comparison = compareText(a.album, b.album, direction);
          break;
        case 'duration':
          comparison = compareNumber(finiteNumber(a.duration), finiteNumber(b.duration), direction);
          break;
        case 'dateAdded':
          comparison = compareNumber(dateValue(a.dateAdded), dateValue(b.dateAdded), direction);
          break;
      }

      if (comparison !== 0) return comparison;
      return compareText(a.title, b.title, 1) || collator.compare(a.id, b.id);
    });
  });

  favoriteTracks = $derived.by(() => this.tracks.filter((track) => this.favoriteIds.has(track.id)));

  filteredFavoriteTracks = $derived.by(() =>
    this.filteredTracks.filter((track) => this.favoriteIds.has(track.id)),
  );

  // Untuk replace TOTAL library (misalnya restore state dari penyimpanan).
  // Jangan gunakan untuk hasil scan satu folder, sebab seluruh sumber lama
  // memang akan diganti.
  setTracks(newTracks: Track[]): void {
    this.tracksByFolder.clear();
    this.scannedFolders = [];
    this.tracks = this.deduplicate(newTracks);
  }

  // Atomic: sukses scan folder -> ganti snapshot milik folder itu saja.
  // Scan folder lainnya tetap ada. Scan ulang folder menghapus file hilang
  // dari snapshot folder tersebut (tanpa menghapus favorite ID).
  upsertFolderTracks(folderPath: string, newTracks: Track[]): void {
    const path = folderPath.trim();
    if (!path) throw new Error('Path folder tidak valid.');

    this.tracksByFolder.set(path, [...newTracks]);
    this.scannedFolders = [...this.tracksByFolder.keys()];
    this.rebuildTracks();
  }

  // Opsional untuk fitur remove folder kelak.
  removeFolder(folderPath: string): void {
    const path = folderPath.trim();
    if (!this.tracksByFolder.delete(path)) return;
    this.scannedFolders = [...this.tracksByFolder.keys()];
    this.rebuildTracks();
  }

  // Kompatibilitas dengan pemanggil lama. Untuk hasil scan baru tetap gunakan
  // upsertFolderTracks agar daftar folder dan track selalu sinkron.
  addFolder(folderPath: string): void {
    const path = folderPath.trim();
    if (!path || this.tracksByFolder.has(path)) return;
    this.tracksByFolder.set(path, []);
    this.scannedFolders = [...this.tracksByFolder.keys()];
  }

  private rebuildTracks(): void {
    const allTracks: Track[] = [];
    for (const folderTracks of this.tracksByFolder.values()) {
      for (const track of folderTracks) allTracks.push(track);
    }
    this.tracks = this.deduplicate(allTracks);
  }

  private deduplicate(newTracks: Track[]): Track[] {
    const unique = new Map<string, Track>();
    for (const track of newTracks) unique.set(trackKey(track), track);
    return [...unique.values()];
  }

  toggleFavorite(trackId: string): void {
    const id = trackId.trim();
    if (!id) return;
    if (this.favoriteIds.has(id)) {
      this.favoriteIds.delete(id);
    } else {
      this.favoriteIds.add(id);
    }
    // Selaraskan juga flag internal pada objek track jika ada
    const track = this.tracks.find((t) => t.id === id);
    if (track) {
      track.isFavorite = this.favoriteIds.has(id);
    }
  }

  isFavorite(trackId: string): boolean {
    return this.favoriteIds.has(trackId);
  }

  setSort(field: SortField): void {
    if (this.sortField === field) {
      this.sortOrder = this.sortOrder === 'asc' ? 'desc' : 'asc';
    } else {
      this.sortField = field;
      this.sortOrder = 'asc';
    }
  }
}

export const library = new LibraryStore();
