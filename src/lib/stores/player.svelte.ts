import type { Track } from '$lib/types/music';

// Data simulasi (mock tracks) untuk menguji UI
export const mockTracks: Track[] = [
  {
    id: '1',
    source: 'local',
    title: 'Midnight City',
    artist: 'M83',
    album: "Hurry Up, We're Dreaming",
    duration: 243,
  },
  {
    id: '2',
    source: 'local',
    title: 'Starboy',
    artist: 'The Weeknd, Daft Punk',
    album: 'Starboy',
    duration: 230,
  },
  {
    id: '3',
    source: 'local',
    title: 'Get Lucky',
    artist: 'Daft Punk, Pharrell Williams',
    album: 'Random Access Memories',
    duration: 369,
  },
  {
    id: '4',
    source: 'local',
    title: 'Resonance',
    artist: 'HOME',
    album: 'Odyssey',
    duration: 212,
  },
  {
    id: '5',
    source: 'local',
    title: 'After Dark',
    artist: 'Mr.Kitty',
    album: 'Time',
    duration: 259,
  },
];

// Kelas penyimpan state pemutar musik terpusat
class PlayerStore {
  // State reaktif global
  currentTrack = $state<Track | null>(mockTracks[0]); // default lagu pertama
  isPlaying = $state(false);
  currentTime = $state(0);
  volume = $state(80);
  queue = $state<Track[]>(mockTracks);

  playTrack(track: Track) {
    this.currentTrack = track;
    this.currentTime = 0;
    this.isPlaying = true;
  }

  togglePlay() {
    if (!this.currentTrack && this.queue.length > 0) {
      this.currentTrack = this.queue[0];
    }
    this.isPlaying = !this.isPlaying;
  }

  playNext() {
    if (!this.currentTrack) return;
    const currentIndex = this.queue.findIndex((t) => t.id === this.currentTrack?.id);
    if (currentIndex !== -1 && currentIndex < this.queue.length - 1) {
      this.playTrack(this.queue[currentIndex + 1]);
    } else {
      // Putar kembali lagu pertama jika antrean habis
      this.playTrack(this.queue[0]);
    }
  }

  playPrevious() {
    if (!this.currentTrack) return;
    const currentIndex = this.queue.findIndex((t) => t.id === this.currentTrack?.id);
    if (currentIndex > 0) {
      this.playTrack(this.queue[currentIndex - 1]);
    } else {
      this.currentTime = 0;
    }
  }
}

// Ekspor satu instance tunggal (Singleton pattern) untuk seluruh aplikasi
export const player = new PlayerStore();
