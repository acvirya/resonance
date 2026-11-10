# Architecture Design Document: Resonance

## 1. High-Level Architecture

Resonance mengadopsi pola arsitektur **Clean Architecture & Event-Driven IPC** berbasis Tauri v2:

```
+------------------------------------------------------------------+
|                    FRONTEND (Webview2 / Webkit)                  |
|  TypeScript + TailwindCSS (Clean UI ala Apple Music / Spotify)   |
|                                                                  |
|  +------------------+  +-------------------+  +---------------+  |
|  | Components       |  | State Stores      |  | Audio Service |  |
|  | (PlayerBar, etc) |  | (Queue, Library)  |  | (IPC Client)  |  |
|  +------------------+  +-------------------+  +---------------+  |
+---------------------------------+--------------------------------+
                                  |
               Tauri IPC Layer (invoke & listen/emit)
                                  |
+---------------------------------v--------------------------------+
|                     BACKEND CORE (Rust)                          |
|                                                                  |
|  +------------------------------------------------------------+  |
|  | Tauri Commands API (Entry Points & Request Handlers)       |  |
|  +------------------------------------------------------------+  |
|  | Domain Services:                                           |  |
|  |  - LibraryScanner: Directory traversal & watcher           |  |
|  |  - MetadataService: ID3 / Vorbis / FLAC tag parsing        |  |
|  |  - AudioEngine: Native audio playback & stream management  |  |
|  |  - YouTubeService: Search, stream extraction, downloader   |  |
|  +------------------------------------------------------------+  |
|  | Native I/O & OS Layer (File System, Rodio/Symphonia, OS)   |  |
+------------------------------------------------------------------+
```

---

## 2. Decision Records & Tech Stack

### Backend (Rust Core)
- **Framework**: Tauri v2 (`@tauri-apps/api`, `@tauri-apps/cli`)
- **Audio Playback Engine**: `rodio` / `symphonia` (Native playback tanpa latency Web Audio, mendukung flac, mp3, wav, ogg).
- **Metadata Tagging**: `lofty` atau `id3` crate (High-performance audio tag reader & writer).
- **Asynchronous Runtime**: `tokio` (Untuk background scanning & parallel I/O tanpa memblokir thread UI).
- **Serialization**: `serde`, `serde_json` (Pertukaran data tipe-aman antara Rust dan TypeScript).

### Frontend (User Interface)
- **Language**: TypeScript (Type safety untuk menjamin keselarasan skema data dengan Rust).
- **Styling**: Tailwind CSS (Utility-first styling untuk membangun antarmuka modern yang cepat dan konsisten).
- **Build Tool**: Vite (Lightning-fast HMR dan optimized bundling).
- **UI Paradigm**: Modular Component-Driven Architecture.

### Inter-Process Communication (IPC)
- **Commands (`invoke`)**: Digunakan untuk request-response (misal: "minta daftar lagu", "scan folder", "edit tag").
- **Events (`emit` / `listen`)**: Digunakan untuk real-time stream data (misal: "playback time tick", "scan progress: 45%", "download progress: 80%").

---

## 3. Directory Layout Standard

```
resonance/
├── docs/                     # Dokumentasi arsitektur, spesifikasi, dan catatan belajar
│   ├── PROJECT_SPEC.md
│   ├── ARCHITECTURE.md
│   ├── ROADMAP.md
│   └── LEARNING_LOG.md
├── src-tauri/                # Rust Native Core
│   ├── Cargo.toml            # Manifest dependency Rust
│   ├── tauri.conf.json       # Konfigurasi Tauri v2
│   └── src/
│       ├── main.rs           # Entry point aplikasi desktop
│       ├── lib.rs            # Core logic & Tauri builder
│       ├── audio/            # Modul audio playback engine
│       ├── scanner/          # Modul scanning folder & parsing metadata
│       └── commands/         # Handler perintah yang dipanggil dari frontend
├── src/                      # Frontend UI
│   ├── index.html            # Entry HTML
│   ├── main.ts               # Entry point TypeScript
│   ├── styles/               # CSS global & Tailwind setup
│   ├── components/           # UI Components (Sidebar, PlayerBar, TrackTable, etc.)
│   ├── services/             # IPC caller wrapper ke Rust
│   └── types/                # TypeScript interface yang mencerminkan Struct di Rust
├── package.json              # Manifest dependency Frontend
└── vite.config.ts            # Konfigurasi bundler Vite
```

