import { invoke } from '@tauri-apps/api/core';
import type { Track } from '$lib/types/music';

// Data simulasi (mock) awal
export const mockTracks: Track[] = [
  {
    id: '1',
    source: 'local',
    title: 'Midnight City',
    artist: 'M83',
    album: "Hurry Up, We're Dreaming",
    duration: 243,
  },
];

class PlayerStore {
  currentTrack = $state<Track | null>(null);
  isPlaying = $state(false);
  currentTime = $state(0);
  volume = $state(80);
  queue = $state<Track[]>([]);

  constructor() {
    // Satu timer tunggal di frontend yang memeriksa detik lagu dari Rust
    if (typeof window !== 'undefined') {
      setInterval(async () => {
        if (this.isPlaying) {
          try {
            const pos = await invoke<number>('get_audio_position');
            this.currentTime = Math.floor(pos);
            // Jika durasi lagu habis, otomatis putar lagu berikutnya di antrean!
            if (this.currentTrack && pos >= this.currentTrack.duration - 0.5) {
              this.playNext();
            }
          } catch {
            // Abaikan jika pemutar belum diinisialisasi
          }
        }
      }, 500);
    }
  }

  async playTrack(track: Track) {
    this.currentTrack = track;
    this.currentTime = 0;

    if (track.source === 'local' && track.filePath) {
      try {
        // Panggil Rust untuk membunyikan file fisik!
        await invoke('play_audio', { filePath: track.filePath });
        this.isPlaying = true;
      } catch (error) {
        console.error('Gagal memutar audio:', error);
        this.isPlaying = false;
      }
    } else {
      this.isPlaying = true;
    }
  }

  async togglePlay() {
    if (!this.currentTrack && this.queue.length > 0) {
      await this.playTrack(this.queue[0]);
      return;
    }

    try {
      // Panggil Rust untuk Pause / Resume
      const playing = await invoke<boolean>('toggle_playback');
      this.isPlaying = playing;
    } catch {
      this.isPlaying = !this.isPlaying;
    }
  }

  async setVolume(newVolume: number) {
    this.volume = newVolume;
    try {
      // Skala 0 - 100 di UI diubah menjadi 0.0 - 1.0 di Rust
      await invoke('set_audio_volume', { volume: newVolume / 100 });
    } catch (error) {
      console.error('Gagal set volume:', error);
    }
  }

  async seek(seconds: number) {
    this.currentTime = seconds;
    try {
      await invoke('seek_audio', { seconds });
    } catch (error) {
      console.error('Gagal seek audio:', error);
    }
  }

  playNext() {
    if (!this.currentTrack || this.queue.length === 0) return;
    const currentIndex = this.queue.findIndex((t) => t.id === this.currentTrack?.id);
    if (currentIndex !== -1 && currentIndex < this.queue.length - 1) {
      this.playTrack(this.queue[currentIndex + 1]);
    } else {
      this.playTrack(this.queue[0]); // Looping ke awal
    }
  }

  playPrevious() {
    if (!this.currentTrack || this.queue.length === 0) return;
    const currentIndex = this.queue.findIndex((t) => t.id === this.currentTrack?.id);
    if (currentIndex > 0) {
      this.playTrack(this.queue[currentIndex - 1]);
    } else {
      this.seek(0);
    }
  }
}

export const player = new PlayerStore();
