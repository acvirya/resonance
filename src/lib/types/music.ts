export interface Track {
  id: string;
  title: string;
  artist: string;
  album: string;
  duration: number; // dalam detik
  filePath?: string; // jalur file fisik (akan diisi oleh Rust nanti)
  coverUrl?: string; // URL gambar cover atau gradient placeholder
}
