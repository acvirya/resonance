# Audit database dan sinkronisasi Resonance

Resonance memakai SQLite lokal sebagai sumber kebenaran Catalogue. Google Drive mengangkut perubahan Catalogue antarinstalasi. Aset, pekerjaan perangkat, dan statistik tetap mengikuti siklus hidup masing-masing. Pemisahan ini memungkinkan pembacaan dan penulisan katalog saat offline, serta membatasi efek pemulihan Drive pada data yang dibagikan.

Audit ini memperbaiki proyeksi anggota playlist, verifikasi riwayat serta checksum sebelum upload, dan akses bersamaan ke file audio. Penerima kini menjeda sinkronisasi saat mendeteksi bahwa snapshot lokal tertinggal dari publikasi instalasinya sendiri. Retry migrasi playlist melewati batch yang sudah commit. Perbaikan mempertahankan protokol Drive v1 dan menaikkan skema `local.db` dari 18 ke 19.

## Peta data

Profil native berada di direktori `music-library` di bawah app local data. SQLite disimpan di `data/local.db` dan `data/events.db` dalam direktori profil tersebut. IndexedDB dan Web Storage berada di profil WebView.

| Data | Penyimpanan | Alur dan cakupan sinkronisasi |
| --- | --- | --- |
| Identitas trek, sumber, metadata efektif, Collections, Favorites | `local.db` → `tracks` | Resolver atau IPC memberi identitas YouTube. Catalogue menormalkan data dan memisahkan metadata sumber dari override. Sync mengirim keanggotaan, favorit, waktu tambah, metadata sumber, dan override. Trek yang hanya diputar atau dilihat tetap lokal sampai masuk Collections. |
| Playlist dan anggota | `local.db` → `playlists`, `playlist_tracks` | Mutasi melalui Catalogue, dengan relasi ke identitas trek. Penambahan anggota memasukkan trek ke Collections. Sync mengirim keberadaan, nama, pin, cover, serta posisi anggota per pasangan playlist dan trek. Jika posisi sama, anggota diurutkan berdasarkan ID YouTube. |
| Pencarian dan daftar | `local.db` → indeks SQLite dan FTS5 `search` | Trigger mengikuti perubahan metadata efektif, termasuk varian judul. Setiap halaman Catalogue membaca jumlah, halaman, dan status aset menggunakan snapshot baca yang sama. Store Svelte menghidrasi hasil yang sedang dipakai. |
| Recents dan keadaan playback | `tracks.recent`, IndexedDB `resonance-playback`, checkpoint `localStorage` | Native merekam waktu putar terakhir. WebView memulihkan snapshot antrean dan checkpoint yang cocok dengan revisinya. Riwayat dan antrean tetap per perangkat. |
| Pekerjaan download, audio, artwork, dan cache | IndexedDB `resonance-downloads`, `local.db` → `assets` dan `cleanup`, filesystem profil | WebView menyimpan niat dan status pekerjaan. Native memeriksa generasi katalog saat menerbitkan audio, menulis manifest, dan merekonsiliasi file saat startup. Download dan penghapusannya tetap lokal. Penghapusan Collections dari Drive ikut menjadwalkan pembersihan aset terkait di perangkat penerima. |
| Undo | `local.db` → `undo_*`, `sync_undo_entities`, `sync_undo_blocked`, filesystem untuk media Undo | Trigger merekam perintah balik dalam transaksi tindakan. Undo yang diizinkan menulis Catalogue sebagai perubahan baru. Perubahan remote dapat memblokir replay lama yang menyentuh entitas yang sama. Jurnal Undo tetap lokal. |
| Events History dan statistik listening | `local.db` → `event_outbox`, `events.db` → `events`, `actions`, dan tabel proyeksi | Native menaruh event dalam outbox. Publisher meng-commit batch ke `events.db` sebelum membersihkan outbox, dengan identitas event untuk menangani retry. Proyeksi dengan cursor membangun statistik listening dan sinyal rekomendasi. Penerapan sync tidak mencatat interaksi pengguna baru. Setelah agregat dan backup terverifikasi, retensi menyimpan event mentah 90 hari, statistik harian 18 bulan, dan total historis per trek tanpa batas waktu. |
| Ekstraksi metadata AI | `local.db` → `metadata_jobs`, `metadata_usage`, `settings` | Worker mengambil pekerjaan, memeriksa token pekerjaan sebelum publikasi, dan menyimpan proposal serta pemakaian. Hasil yang sudah diterapkan ke Catalogue ikut sinkron sesuai field metadata. Proposal, log biaya, pengaturan provider, dan kredensial tetap lokal. |
| Karakteristik audio dan rekomendasi | `local.db` → `feature_*`, `recommendation_exclusions`, `settings` | Pekerjaan ekstraksi membuat payload per hash audio dan profil model, lalu menghubungkannya ke trek. Rekomendasi membaca data ini bersama katalog dan sinyal Events History. Payload, status pekerjaan, tag, serta preferensi rekomendasi tetap lokal. |
| Langganan kanal | `local.db` → `channel_subscriptions`, `subscription_uploads`, `subscription_preferences` | Worker mengambil update kanal yang jatuh tempo. Hasil hanya dipublikasikan jika token langganan masih cocok. Feed melakukan deduplikasi berdasarkan ID video dan tetap per perangkat bersama langganannya. |
| Preferensi UI, navigasi, log kesalahan, dan kredensial | `localStorage`, `sessionStorage`, IndexedDB `resonance-error-log`, penyimpanan kredensial platform | WebView memulihkan preferensi dan posisi navigasi. Log kesalahan memakai retensi 30 hari. Otorisasi Drive memakai penyimpanan kredensial OS pada desktop atau Google Play Services di Android. Data ini berada di luar Catalogue Sync. |

Implementasi utama ada di [Catalogue](../src-tauri/src/catalogue/mod.rs), [Media Storage](../src-tauri/src/media_storage/mod.rs), [Events History](EVENTS_HISTORY.md), [metadata AI](../src-tauri/src/llm_metadata), [Audio Features](../src-tauri/src/audio_features), dan [Subscriptions](../src-tauri/src/subscriptions.rs).

## Batas transaksi dan pemulihan lokal

```mermaid
flowchart LR
  WebView --> IPC[Tauri IPC]
  IPC --> Catalogue
  Catalogue --> Local[(local.db)]
  Catalogue --> Assets[Media Storage dan filesystem]
  Local --> Publisher[Publisher Events History]
  Publisher --> Events[(events.db)]
  Local <--> Sync[Worker Catalogue Sync]
  Sync <--> Drive[Google Drive appDataFolder]
  WebView --> Session[(IndexedDB dan Web Storage)]
```

- Proses native memegang lease per profil. `local.db` memakai WAL, foreign keys per koneksi, dan transaksi `IMMEDIATE` untuk perubahan domain. Mutasi Catalogue menyimpan perubahan, kunci sync, dan catatan Undo atau event yang berlaku di transaksi yang sama.
- File audio dan SQLite memiliki titik commit berbeda. Media Storage memakai staging, manifest, generasi trek, jurnal `cleanup`, serta pemulihan publikasi dan Undo. Database dan file harus cocok sebelum audio dilaporkan tersedia. Cleanup yang dipicu sync memakai mutex aset yang sama dengan publikasi, audit storage, dan Undo untuk mencegah pemrosesan entri cleanup lama menghapus unduhan baru.
- Migrasi Catalogue membaca data lama dari `localStorage` dan snapshot folder dari IndexedDB `resonance-library`. Migrasi menyalin data dalam batch dan menulis penanda `migration-v2` setelah seluruh langkah berhasil. Setiap batch playlist menyimpan progres dalam transaksi yang sama dengan data batch. Retry melewati batch yang sudah commit dan mempertahankan nama, pin, cover, serta urutan entri yang sudah ada. Data WebView lama dipertahankan untuk pemulihan. IndexedDB download memiliki migrasi sendiri dan merekonsiliasi pekerjaan dengan status aset native.
- Sebelum upgrade `local.db`, snapshot `VACUUM INTO` memuat seluruh data yang sudah commit, termasuk perubahan yang masih ada di WAL. Skema 19 memperbaiki baris keanggotaan playlist yang hilang menggunakan register sync yang sudah tersimpan. Migrasi memeriksa token kedua induk dan melewatkan keanggotaan dengan perubahan lokal yang menunggu. Perbaikan berlangsung dalam satu transaksi dengan trigger sync dan event dinonaktifkan selama proyeksi. Identitas perangkat, progres, inbox, dan outbox dipertahankan. Skema 18 sebelumnya menahan replay Undo Catalogue lama pada profil yang pernah tersambung karena sebagian entitas mungkin luput dari pencatatan. Undo untuk tindakan yang hanya berlaku di perangkat tetap tersedia.
- Pembuka `events.db` memeriksa versi skema sebelum mengubah mode jurnal. Database dari versi yang lebih baru ditolak tanpa menulis pengaturan jurnalnya. Skema Events History tetap versi 6.
- Penulisan cover playlist memvalidasi nilai yang dipakai bersama oleh Catalogue Sync dan backup. Cover lama yang tidak sesuai akan ditampilkan dan diekspor dengan fallback. Ini memungkinkan isi playlist tetap dibaca dan dikirim walau cover lamanya tidak didukung.
- Backup JSON memulihkan trek dan playlist melalui merge. Koleksi yang hanya ada di profil lokal dipertahankan. Untuk playlist dengan ID yang sama, anggota dan urutan mengikuti backup. Snapshot SQLite pra-migrasi ditujukan untuk pemulihan administratif saat aplikasi ditutup dan hanya mencakup `local.db`.

Detail implementasi ada di [koneksi profil](../src-tauri/src/persistence.rs), [backup katalog](../src-tauri/src/catalogue/backups.rs), dan [migrasi WebView](../src/lib/services/library.ts).

## Alur Catalogue Sync

1. **Hubungkan akun.** Preview merekonstruksi Catalogue Drive di profil sementara. Konfirmasi pertama membuat backup lokal, mengikat akun ke instalasi, memberi token keanggotaan pada entitas yang sudah ada, lalu mengantrekannya. Perangkat lain memakai akun yang sama. Disconnect mempertahankan antrean dan ikatan akun.
2. **Rekam perubahan lokal.** Trigger memasukkan kunci ke `sync_dirty`. Worker membaca primary key secara terbalik agar trek dan playlist diproses sebelum anggota tanpa sortir tambahan. Worker mengambil nilai lokal dan membandingkannya dengan register yang telah dilihat, lalu menyimpan patch, nomor urut, progres, dan payload outbox dalam satu transaksi. Batch dibelah di batas entitas ketika mendekati batas 4 MiB agar field yang dibutuhkan untuk membuat entitas tiba bersama.
3. **Ambil perubahan Drive.** Pemindaian penuh mengambil cursor awal sebelum listing, memvalidasi identitas dan isi file, lalu mengejar perubahan setelah cursor itu. Putaran biasa membaca halaman Changes API dan menyimpan cursor setelah semua berkas pada halaman tercatat di SQLite. File dari instalasi sendiri harus cocok dengan file yang telah dicatat atau payload dan ID Drive yang masih menunggu konfirmasi. Pada pemindaian penuh, worker membuat backup bila ada patch yang menunggu dan menunda penyimpanan cursor sampai penerapan serta verifikasi riwayat selesai.
4. **Terapkan dalam urutan kausal.** `sync_inbox` menunggu nomor urut berikutnya dan dependensi vektor progres. Worker menyimpan register, memproyeksikan Catalogue, memperbarui progres, dan menghapus inbox yang diproses dalam satu transaksi per batch. Penerapan remote menekan trigger sync dan Events History. Sebelum upload, worker memeriksa inbox yang masih tertahan dan revisi yang dikonfirmasi perangkat lain. Jika putaran inkremental menemukan celah, worker mengulang dengan pemindaian penuh. Jika riwayat tetap kurang, upload tertahan dan hasil batch yang sudah commit tetap tersimpan.
5. **Gabungkan per field.** Perubahan independen bergabung, edit manual menang atas otomatis ketika bersamaan, dan nilai manual yang bersaing dapat dipilih pengguna. Penghapusan menang atas edit bersamaan. Token keanggotaan membatasi klaim pada generasi induk yang masih aktif. Jika keberadaan trek atau playlist berubah, worker menghitung ulang posisi anggota dari register, termasuk anggota yang sempat tersembunyi. Edit resolusi menjadi operasi baru.
6. **Unggah dan konfirmasi.** Worker membandingkan checksum acknowledgement lokal yang tersedia dengan milik peer pada vektor progres yang sama sebelum upload. Perbedaan menahan unggahan. ID file Drive yang direservasi disimpan sebelum upload supaya retry dapat memakai ID yang sama. Setiap perangkat menerbitkan progres dan checksum register setelah batch selesai diunggah. Status **Same catalogue** mensyaratkan checksum yang sama pada vektor progres yang sama dan antrean lokal sudah menyusul. Perubahan lokal baru tetap dapat masuk setelah status dibaca.

Svelte menjalankan sync saat startup, koneksi kembali, fokus, perubahan visibilitas, dan polling 45 detik. **Sync now** dapat menjalankan pertukaran langsung. Gate native memastikan satu pertukaran berjalan pada satu waktu. Operasi jaringan berada di luar transaksi SQLite. [Worker sync](../src-tauri/src/catalogue_sync/worker.rs) · [Register dan repositori sync](../src-tauri/src/catalogue_sync/store.rs) · [Kontrak sync](CATALOGUE_SYNC_PLAN.md)

## Risiko yang masih terbuka

| Risiko | Dampak |
| --- | --- |
| Riwayat Drive tumbuh tanpa pemangkasan atau snapshot ringkas | Waktu bergabung dan membaca ulang bertambah seiring jumlah batch dan acknowledgement. Pemangkasan perlu menyertakan progres, penanda hapus, dan jalur masuk ulang untuk perangkat yang lama offline. |
| Protokol membatasi vektor pada 128 instalasi, tanpa pensiun perangkat | Profil dengan riwayat banyak instalasi dapat mencapai batas walau sebagian perangkat sudah tidak aktif. Menghapus state perangkat secara sepihak dapat menghilangkan dependensi kausal. |
| Satu entitas yang sendiri melampaui batas file | Pemecahan batch melindungi katalog besar berisi entitas yang muat. Entitas tunggal yang tidak muat menghasilkan error dan tetap di antrean. |
| Integritas riwayat hanya bisa dinilai dari bukti yang masih ada | Batch yang hilang dapat terdeteksi lewat catatan setempat, dependensi, atau acknowledgement yang masih ada. Pada instalasi baru, penghapusan semua bukti suatu revisi dapat terlihat seperti riwayat lebih pendek. |
| Migrasi WebView lama melintasi beberapa transaksi | Gangguan mempertahankan salinan lama dan membuka jalur retry. Progres batch playlist dicatat sejak perbaikan ini. Impor trek dan aset lama dapat dipanggil ulang sampai penanda global tersimpan. Batch playlist yang sudah sempat ditulis versi lama juga belum memiliki checkpoint. |
| Pemulihan snapshot SQLite lama membawa identitas sync yang sama | Jika Drive masih menyimpan publikasi yang lebih baru dari instalasi itu, sync berhenti saat menemukannya. Pemulihan administratif masih memerlukan rekonsiliasi riwayat. Backup JSON melalui fitur restore menghindari rollback identitas dan progres perangkat. |

Verifikasi kode memakai profil sementara, SQLite dan filesystem native, Drive tiruan, serta fixture WebView. Regresi baru mencakup keanggotaan yang muncul kembali dalam dua urutan pengiriman, upgrade replika lama dengan penghapusan lokal yang belum diunggah, pemulihan batch yang terlewat di feed inkremental, penahanan upload saat checksum berbeda atau snapshot tertinggal, dan retry migrasi playlist setelah suntingan lokal. `EXPLAIN QUERY PLAN` juga mengonfirmasi bahwa `sync_dirty` dapat dibaca tanpa tabel sementara untuk pengurutan. Verifikasi perubahan ini belum mencakup akun Drive nyata atau APK Android terpasang.
