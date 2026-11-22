# Transisi arsitektur Resonance

Resonance akan memperjelas batas modul di dalam aplikasi Tauri dan SvelteKit yang sama. Kepemilikan data dan aturan bisnis menentukan batas setiap modul. SQLite dan penyimpanan aset tetap bisa dipakai bersama melalui kontrak yang jelas. Implementasi yang berlaku dijelaskan di [ARCHITECTURE.md](ARCHITECTURE.md).

## Urutan dan progres

| Tahap | Status | Hasil yang dituju |
| --- | --- | --- |
| 1. YouTube Resolver | Selesai di backend | Pencarian track dan artist, metadata YouTube Music, deskripsi video, serta pemilihan dan resolusi extractor kini berada dalam satu modul native. Playback, Downloads, dan ekstraksi AI memakai resolver bersama. |
| 2. Catalogue dan Media Storage | Direncanakan | Catalogue memiliki keanggotaan, playlist, favorit, Recents, dan metadata efektif. Media Storage memiliki cache, audio offline, manifest, staging, audit, batas disk, dan penampungan audio untuk Undo. |
| 3. Penerapan metadata AI | Direncanakan | LLM Metadata Extractor memiliki konfigurasi, antrean, proposal, review, dan usage. Catalogue menerapkan usulan serta mengelola edit pengguna, FTS, dan Undo. |
| 4. Playback dan Downloads | Direncanakan | Playback memiliki queue, identitas entry, shuffle/repeat, sesi, prebuffer, dan UI player. Downloads memiliki antrean persisten, deduplikasi sumber, retry, progress, pembatalan, dan auto-download. Kelompokkan UI dan tes per fitur mengikuti batas ini. |

## Hasil tahap 1

- `src-tauri/src/youtube_resolver/` memiliki kebijakan fallback, race, validasi identitas dan URL audio, serta cache metadata sumber.
- `src-tauri/src/online.rs` merakit data katalog dan hasil resolver di batas IPC. Transfer audio, prebuffer, dan proxy masih dikoordinasikan di lapisan ini sampai tahap pemisahan berikutnya.
- Fixture native mencakup fallback dan race extractor, pagination artist, cache metadata di beberapa konsumen, penggabungan hasil dengan katalog melalui IPC, dan pemakaian audio cache dari alur pemutaran dan unduhan.
- Smoke test NewPipe bawaan lulus di Windows untuk path verbatim dan direktori dengan spasi. Tes native lainnya memakai fixture lokal.
- Regresi browser lulus untuk Explore, prebuffer, playback offline, Downloads, dan Metadata Manager.

## Kontrak yang dipertahankan

- ID video YouTube tetap menjadi identitas sumber. Setiap kemunculan di queue punya `queueEntryId`. Aset memiliki hash dari byte audio. UI bisa menggabungkan data dari ketiganya untuk ditampilkan.
- YouTube Resolver memakai `Track` sebagai tipe hasil bersama. Koordinasi online menggabungkan hasil resolver dengan data Catalogue sebelum mengirimkannya ke UI. Kepemilikan tipe sumber dan metadata efektif ditinjau saat pemisahan Catalogue.
- Aksi lintas modul memiliki alur koordinasi eksplisit. Penghapusan dari Collections mengoordinasikan pembatalan download, perubahan keanggotaan, jadwal cleanup, dan Undo. Pemeriksaan generasi aset tetap mencegah transfer lama memublikasikan ulang audio.
- Selesaikan tiap tahap dalam commit atomik dengan tes regresi. Pertahankan kontrak IPC dan format data pada tahap pemisahan kode. Uji kegagalan sumber dengan fixture dan gunakan simulasi jika menyentuh skenario disk penuh.

## Fitur setelah transisi

- **Audio Feature Extractor** membaca audio lengkap melalui Media Storage. Hasil analisis seperti genre, mood, dan valence memakai hash audio dan versi extractor sebagai identitas, dengan asal data terpisah dari edit metadata pengguna.
- **Recommendation** membaca Catalogue, hasil analisis audio, dan sinyal playback. Home dapat memakai rekomendasi berbasis katalog lebih awal. Playback menjalankan hasil rekomendasi ketika pengguna memilih aksi pemutaran atau queue.
