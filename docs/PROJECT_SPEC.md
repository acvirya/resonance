# Project Specification: Resonance Desktop & Mobile Music Player

## 1. Product Overview
**Resonance** adalah pemutar musik modern, bersih, dan berkinerja tinggi yang menggabungkan koleksi file audio lokal dengan streaming dan pengunduhan musik online (YouTube / YouTube Music) dalam satu antarmuka terpadu.

Aplikasi ini dibangun menggunakan arsitektur hybrid modern dengan **Tauri v2** (Rust core backend + Webview frontend dengan TypeScript & TailwindCSS), dirancang untuk performa hemat sumber daya, privasi tinggi, dan portabilitas lintas platform (Windows, Android, Linux).

---

## 2. Target Users & Personal Use Cases
- Pengguna pribadi yang memiliki arsip file audio lokal kualitas tinggi (MP3, FLAC, WAV, dll.) namun tetap ingin mencari, mendengarkan, dan mengunduh musik baru secara instan dari YouTube.
- Pengguna yang menginginkan antarmuka bersih tanpa bloatware/iklan seperti pada platform streaming komersial, dengan kendali penuh atas file dan metadata.

---

## 3. Scope & Feature Matrix

### Phase 1: MVP (Minimum Viable Product) - Local Player
- [ ] **Folder Scanning**: Pemindaian otomatis folder musik lokal (rekursif) saat startup atau di-refresh.
- [ ] **Metadata Extraction**: Membaca metadata audio (Judul, Artis, Album, Durasi, Track Number, Album Artwork) langsung dari file menggunakan library audio tag di Rust.
- [ ] **Playback Engine**: Play, Pause, Resume, Stop, Seek to position, Volume control, Mute.
- [ ] **Queue & Playlist Management**: Antrean putar dinamis (Next, Previous, Shuffle, Repeat 1 / Repeat All).
- [ ] **Modern UI/UX**: Desain clean ala Apple Music / Spotify (Sidebar navigasi, Main library grid/table, Bottom persistent player bar).
- [ ] **Local Search**: Pencarian instan (fuzzy filtering) berdasarkan judul, artis, atau album.

### Phase 2: Metadata Management & Enhanced Control
- [ ] **Tag Editor**: Pengeditan metadata ID3/Vorbis langsung dari UI dan penulisan kembali ke file fisik via Rust.
- [ ] **Global Media Shortcuts**: Kontrol playback menggunakan tombol media keyboard saat aplikasi di latar belakang.
- [ ] **System Tray & Mini Player**: Minimalkan ke tray, notifikasi pergantian lagu.

### Phase 3: Online Integration (YouTube / YouTube Music)
- [ ] **Online Search**: Integrasi pencarian audio/video dari YouTube.
- [ ] **Online Streaming**: Memutar audio streaming langsung dari YouTube tanpa harus mengunduh terlebih dahulu.
- [ ] **Downloader Engine**: Mengunduh audio YouTube ke folder lokal pilihan, mengonversi format, dan menulis metadata otomatis.

### Phase 4: Sync & Cross-Platform (Advanced)
- [ ] **Hybrid Sync Engine**: Sinkronisasi data playlist/favorit via cloud storage (Google Drive) dan sinkronisasi file audio via P2P antar-perangkat di jaringan lokal.
- [ ] **Android Build**: Kompilasi target mobile (APK) menggunakan Tauri v2 Android toolchain.
- [ ] **Linux Build**: Packaging untuk distribusi Linux (AppImage/Debian).

---

## 4. Non-Functional Requirements
- **Performance**: Startup cepat (< 1 detik), penggunaan memori RAM rendah (< 120MB saat idle/playing).
- **Safety & Stability**: Bebas crash memori di sisi backend berkat memory-safety Rust.
- **Maintainability**: Kode terdokumentasi rapi, pemisahan tanggung jawab yang jelas (Separation of Concerns), dan test coverage untuk logika inti.

