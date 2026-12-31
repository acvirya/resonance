import type { LocalizedTitle, TrackMetadata } from './metadata-ai';

export type AudioSource = 'local' | 'youtube';

export type TrackArtwork = Pick<Track, 'id' | 'youtubeId' | 'title' | 'coverUrl' | 'filePath'> & {
  hasLocalCover?: boolean;
};

export interface Track {
  /** Session-only identity of one queue occurrence; never a catalogue/source identity. */
  queueEntryId?: string;
  /** Display-only title variants retained in playback checkpoints. */
  sessionTitles?: LocalizedTitle[];
  inLibrary?: boolean;
  downloaded?: boolean;
  // 1. Identitas & Sumber
  id: string;
  source: AudioSource;
  /** Editable music title displayed throughout the UI. */
  title: string;
  /** Source title, preferring YouTube Music; never exposed in the editor. */
  rawTitle?: string;
  /** Source includes YouTube Music metadata, possibly from a partial search result. */
  musicMetadata?: boolean;
  /** Exact Music metadata lookup succeeded and is persisted. */
  musicMetadataResolved?: boolean;
  musicTitleAvailable?: boolean;
  metadata?: TrackMetadata;
  artist?: string;
  album?: string; // Opsional: YouTube video/single mungkin tidak memiliki album
  duration: number; // Durasi dalam detik

  // 2. Lokasi Fisik / Identitas Jaringan
  filePath?: string; // Path aset audio yang dikelola aplikasi
  youtubeId?: string; // ID video YouTube (untuk online stream)

  // 4. Spesifikasi Audio Teknis
  format?: string; // 'mp3' | 'flac' | 'wav' | 'opus'
  bitrate?: number; // kbps (misal: 320)
  fileSize?: number; // bytes

  // 5. Artwork / Sampul
  coverUrl?: string; // URL seragam untuk UI (HTTP URL atau Tauri Asset Protocol)
  hasEmbeddedCover?: boolean; // Menandai apakah file audio memiliki gambar internal

  // 6. Data Pengguna (Personal Library)
  isFavorite?: boolean;
  playCount?: number;
  dateAdded?: number; // Unix timestamp
}
