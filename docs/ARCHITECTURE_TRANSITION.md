# Transisi arsitektur Resonance

Resonance akan memperjelas batas modul di dalam aplikasi Tauri dan SvelteKit yang sama. Kepemilikan data dan aturan bisnis menentukan batas setiap modul. SQLite dan penyimpanan aset tetap bisa dipakai bersama melalui kontrak yang jelas. Implementasi yang berlaku dijelaskan di [ARCHITECTURE.md](ARCHITECTURE.md).

## Urutan dan progres

| Tahap | Status | Hasil yang dituju |
| --- | --- | --- |
| 1. YouTube Resolver | Selesai di backend | Pencarian track dan artist, metadata YouTube Music, deskripsi video, serta pemilihan dan resolusi extractor kini berada dalam satu modul native. Playback, Downloads, dan ekstraksi AI memakai resolver bersama. |
| 2. Catalogue dan Media Storage | Selesai di backend | Catalogue memiliki keanggotaan, playlist, favorit, Recents, metadata efektif, dan backup. Media Storage memiliki cache, audio offline, manifest, staging, audit, batas disk, dan penampungan audio untuk Undo. |
| 3. LLM Metadata Extractor | Selesai di backend | LLM Metadata Extractor memiliki konfigurasi, antrean, proposal, review, dan usage. Catalogue menerapkan usulan serta mengelola edit pengguna, FTS, dan Undo. |
| 4. Playback dan Downloads | Direncanakan | Playback memiliki queue, identitas entry, shuffle/repeat, sesi, prebuffer, dan UI player. Downloads memiliki antrean persisten, deduplikasi sumber, retry, progress, pembatalan, dan auto-download. Kelompokkan UI dan tes per fitur mengikuti batas ini. |

## Hasil tahap 1

- `src-tauri/src/youtube_resolver/` memiliki kebijakan fallback, race, validasi identitas dan URL audio, serta cache metadata sumber.
- `src-tauri/src/online.rs` merakit data katalog dan hasil resolver di batas IPC. Transfer audio, prebuffer, dan proxy masih dikoordinasikan di lapisan ini sampai tahap pemisahan berikutnya.
- Fixture native mencakup fallback dan race extractor, pagination artist, cache metadata di beberapa konsumen, penggabungan hasil dengan katalog melalui IPC, dan pemakaian audio cache dari alur pemutaran dan unduhan.
- Smoke test NewPipe bawaan lulus di Windows untuk path verbatim dan direktori dengan spasi. Tes native lainnya memakai fixture lokal.
- Regresi browser lulus untuk Explore, prebuffer, playback offline, Downloads, dan Metadata Manager.

## Hasil tahap 2

- `src-tauri/src/catalogue/` memiliki query dan indeks pencarian, mutasi katalog, pemilihan kandidat auto-download, serta impor, ekspor, dan backup. `Track` tetap menjadi bentuk data yang dipertukarkan melalui IPC.
- `src-tauri/src/media_storage/` memiliki siklus hidup audio dan cover, referensi aset SQLite, cache dan eviction, pengukuran ruang, audit, staging, serta pemindahan file untuk Undo. Playback dan Downloads menggunakan handle penyimpanan untuk membaca atau menerbitkan aset.
- Kedua modul memakai satu database lokal melalui `persistence.rs`. Penghapusan dari Collections mencatat mutasi katalog dan jadwal cleanup dalam satu transaksi. `history.rs` mengoordinasikan Undo katalog dan aset. Generation sumber dan invalidasi transfer cache dibagi oleh seluruh handle penyimpanan dalam satu profil.
- Kontrak IPC, skema SQLite, dan layout file tetap sama. Tes IPC menggunakan state terpisah untuk memeriksa status offline, cover, audit, clear cache, Delete Download, dan pemulihan file melalui Undo.
- Tes native memeriksa pembatalan audit saat hashing, validasi ulang sebelum repair, publikasi audio yang terputus, simulasi disk penuh, dan invalidasi transfer cache lintas handle.

## Hasil tahap 3

- `src-tauri/src/llm_metadata/` memiliki konfigurasi OpenRouter, kredensial per profil, worker, antrean, retry, proposal, review, dan riwayat pemakaian. Worker memakai YouTube Resolver untuk mengambil judul dan deskripsi video. Penyimpanan hasil provider mencatat proposal dan usage.
- `src-tauri/src/catalogue/metadata.rs` memiliki snapshot metadata sumber, proyeksi metadata efektif, edit manual, penerapan field yang disetujui, dan reset. Catalogue memperbarui indeks judul multibahasa dan mencatat satu tindakan Undo untuk tiap konfirmasi, termasuk konfirmasi massal.
- Extractor dan Catalogue memakai koneksi ke SQLite profil yang sama. Review memeriksa keanggotaan, kelayakan, dan token proposal di transaksi yang dipakai Catalogue untuk menulis. Reset membatalkan hasil ekstraksi lama di transaksi yang sama. Indeks kelayakan milik Catalogue mendukung antrean otomatis saat keanggotaan atau metadata berubah.
- Versi skema, command IPC, payload, dan event Metadata Manager tetap sama. Tes IPC mencakup pencarian judul alternatif setelah konfirmasi dan munculnya kembali proposal setelah Undo. Tes migrasi mencakup pemulihan job, konfigurasi, dan usage lama sesuai versi asal.

## Kontrak yang dipertahankan

- ID video YouTube tetap menjadi identitas sumber. Setiap kemunculan di queue punya `queueEntryId`. Aset memiliki hash dari byte audio. UI bisa menggabungkan data dari ketiganya untuk ditampilkan.
- YouTube Resolver memakai `Track` sebagai tipe hasil bersama. Koordinasi online menggabungkan hasil resolver dengan metadata efektif milik Catalogue sebelum mengirimkannya ke UI.
- Aksi lintas modul memiliki alur koordinasi eksplisit. Penghapusan dari Collections mengoordinasikan pembatalan download, perubahan keanggotaan, jadwal cleanup, dan Undo. Pemeriksaan generasi aset tetap mencegah transfer lama memublikasikan ulang audio.
- Selesaikan tiap tahap dalam commit atomik dengan tes regresi. Pertahankan kontrak IPC dan format data pada tahap pemisahan kode. Uji kegagalan sumber dengan fixture dan gunakan simulasi jika menyentuh skenario disk penuh.

## Fitur setelah transisi

- **Audio Feature Extractor** membaca audio lengkap melalui Media Storage. Hasil analisis seperti genre, mood, dan valence memakai hash audio dan versi extractor sebagai identitas, dengan asal data terpisah dari edit metadata pengguna.
- **Recommendation** membaca Catalogue, hasil analisis audio, dan sinyal playback. Home dapat memakai rekomendasi berbasis katalog lebih awal. Playback menjalankan hasil rekomendasi ketika pengguna memilih aksi pemutaran atau queue.
