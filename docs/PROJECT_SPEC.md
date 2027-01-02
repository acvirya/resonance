# Project Specification: Resonance

## 1. Produk dan cakupan

Resonance adalah pemutar musik desktop yang berfokus pada YouTube dan YouTube Music. Semua audio berasal dari streaming atau download YouTube; aplikasi tidak lagi mengindeks folder musik eksternal. Satu track memiliki ID video dan dapat memiliki path aset offline secara bersamaan.

Implementasi desktop sampai Phase 3 tersedia. Persyaratan library terbaru menggantikan rancangan lama berupa pemutar file lokal, scanner folder dan editor tag fisik. Lihat [README](../README.md) untuk penggunaan, [panduan pengembangan](DEVELOPMENT.md) untuk build, serta [arsitektur](ARCHITECTURE.md) untuk keputusan penyimpanan dan alur data.

## 2. Fitur

### Phase 1: Collections terkelola dan playback

- [x] Collections eksplisit: Add to collections tidak memerlukan download atau favorit.
- [x] Identitas kanonis `youtube:<video ID>`; streaming dan download tidak membuat track duplikat.
- [x] Katalog SQLite persisten dengan paging maksimal 200 track, indeks sorting dan pencarian judul/artis/album melalui FTS.
- [x] Play, pause, resume, stop, seek, volume, mute, queue, next/previous, shuffle dan repeat.
- [x] Playlist dengan overview, pencarian nama, detail, pin, cover otomatis/ikon/warna dan batch Queue Next/Last.
- [x] Collections sebagai induk: Favorite, Add to playlist dan Download otomatis menambah keanggotaan; Unfavorite dan Remove from playlist mempertahankannya. Streaming, queue dan riwayat tidak menambahkan Collections.
- [x] Submenu playlist dengan pencarian dan checkbox keanggotaan; baris track hanya menyediakan tombol Favorite dan menu aksi.
- [x] Pilih banyak track dengan Ctrl/Meta, rentang Shift, atau tekan lama di mobile. Toolbar menyediakan download, playlist, Queue Next/Last, hapus download dan hapus dari Collections. Mutasi kelompok menjadi satu Undo; konfirmasi menjelaskan dampak penghapusan. Seleksi dibatasi halaman yang sedang dimuat agar tetap terukur.
- [x] Satu badge pasif 10 px di kanan atas judul pada daftar, queue dan player (termasuk mini), tetap terlihat setelah elipsis: ikon Library untuk anggota, diganti centang abu-abu untuk download offline; tanpa indikator di luar Collections. Status mengikuti perubahan tanpa reload; cache playback saja tidak dianggap offline.
- [x] Home untuk rekomendasi mendatang; Library sebagai hub Recents, Collections, Favorites, Playlists dan Downloads; Downloads hanya melalui hub Library tanpa pintasan terpisah di sidebar. Collections menggantikan nama halaman Library lama. Empat navigasi utama Home/Explore/Library/Settings memakai bottom bar mobile tanpa burger menu, serta rail/sidebar desktop.
- [x] UI responsif, virtual list, scrollbar khusus, toast error dan spinner persiapan audio pada tombol Play.
- [x] Cover memakai sidecar lokal/metadata Music dengan fallback ke thumbnail video yang sama; sumber gagal tidak diulang saat metadata lain berubah. Jika semua gambar gagal, placeholder menjaga layout di daftar, queue, playlist dan seluruh mode player.
- [x] Player bar ringkas di bawah 768 px: informasi lagu, badge, Favorite mulai 375 px dan Play/Pause. Tablet mulai 768 px memakai layout desktop dengan playback di tengah tanpa expanded player. Mobile mendukung swipe seluruh bar; panel penuh dimulai dari atas dan scrollable, dengan header/menu aksi, cover, informasi dengan Favorite/queue berdampingan, seekbar, lalu playback. Volume tersedia di Settings dan tersinkron langsung dengan player; expanded tidak menampilkan volume. Swipe turun saat berada di atas, Back atau Esc menutup panel. Slider volume bar maksimal 128 px; mini desktop tetap terpisah.
- [x] Drawer mobile muncul dari bawah dengan indikator drag turun; desktop dari samping, di bawah title bar. Queue terbuka di atas expanded player tanpa menutupnya; klik luar/Esc atau drag turun menutup drawer dan mengembalikan fokus ke tombol queue pada player yang sama. Queue menyediakan pencarian judul/artis/album yang bertahap dan virtualisasi, clear berupa ikon trash, tanpa tombol X header; indeks antrean tetap benar setelah filter.

### Phase 2: Metadata dan kontrol desktop

- [x] Metadata YouTube Music berdasarkan ID video yang sama; pengayaan hasil Explore secara progresif.
- [x] Judul sumber (`rawTitle`) terpisah dari judul musik yang dapat diedit; judul Music diprioritaskan, dengan fallback judul video. Uploader/channel tidak disimpan atau dijadikan artist. Artist kosong ditampilkan sebagai Unknown Artist. Migrasi menjaga edit pribadi dan pencarian terindeks.
- [x] Editor metadata katalog hanya untuk anggota Collections. Judul per bahasa, artis, dan deskripsi konteks dapat diedit. Album bersumber dari YouTube Music. Perubahan disimpan di database tanpa menulis tag audio atau mengubah SHA aset.
- [x] Cover offline sebagai sidecar di folder aset yang sama.
- [x] Global media keys, tray, mini player always-on-top dan notifikasi saat tidak fokus.
- [x] Title bar custom dengan menu mini/full, minimize/maximize/restore/close, drag dan double-click maximize.
- [x] Preferensi Close/Alt+F4: Hide to Tray (default) atau keluar aplikasi.

### Phase 3: Integrasi online dan aset offline

- [x] Search selalu YouTube Music dan YouTube tanpa API resmi/API key, fallback otomatis, deduplikasi dan hasil parsial jika satu katalog gagal. Explore tidak menampilkan tombol pintasan Downloads; antrean tersedia dari navigasi aplikasi.
- [x] Explore Tracks dan Artists menambahkan hasil dengan **Load more** selama masih ada kelanjutan. Trek dan artis yang telah tampil dideduplikasi menurut ID.
- [x] Explore Artist dapat mencari trek dengan kata kunci di kanal yang sedang dibuka. yt-dlp memakai pencarian kanal YouTube. NewPipe dan katalog YouTube Music menjadi cadangan dengan pencocokan judul per batch. **Load more** menambahkan hasil kanal dan pencarian kata kunci. Kata kunci dan hasil yang sudah dimuat dipertahankan saat Back.
- [x] yt-dlp dan NewPipe berlomba untuk resolusi stream valid pertama; pembatalan provider lain dan retry playback melalui provider alternatif.
- [x] Seluruh tool/runtime dibundel, tanpa konfigurasi provider atau PATH pengguna.
- [x] Download format sumber ke penyimpanan internal: SHA-256 byte audio, manifest dan cover sidecar; tanpa konversi/tag injection.
- [x] Deduplikasi per video, termasuk unduhan bersamaan; promosi cache menjadi download di tempat. Aksi Download dinonaktifkan untuk lagu yang sudah tersedia offline.
- [x] Cache bersama persisten, aktif default, batas 500 track dan 5 GB (1 GB = 1024 pangkat 3 byte). Kedua batas berlaku bersamaan, masing-masing 0 tanpa batas; LRU hanya menghapus aset cache, bukan download eksplisit. Settings menampilkan jumlah dan ukuran audio cache versus download, penampungan Undo (batas 1 GiB), staging, database/WAL, cover/manifest/aset lain, dan ruang disk tersedia. Pengukuran storage gabungan mengulang pembacaan jika ada perubahan selama proses. Satuan adaptif dan refresh manual; transfer menolak ruang rendah dengan cadangan 256 MiB serta menangani kegagalan I/O tanpa availability palsu.
- [x] Delete download menghapus audio/cover/manifest serta membatalkan transfer lama, sambil mempertahankan lagu di Collections, favorit, playlist dan riwayat.
- [x] Downloads memiliki dua chip: Downloaded (default, daftar offline Collections dengan pencarian dan pemuatan rentang virtual) dan Download History (antrean/riwayat transfer, dipertahankan setelah reload). Menghapus history tidak menghapus audio. Download History mengelola progress, antrean, cancel/retry dan download seluruh playlist dengan satu worker, jeda 10 sampai 12 detik setelah operasi YouTube selesai, termasuk jika gagal, cooldown 60 detik untuk HTTP 403 dengan maksimal tiga retry otomatis per job, deduplikasi, penambahan bertahap serta virtualisasi. Antrean disimpan atomik di IndexedDB sebelum transfer; setelah restart job aktif menjadi interrupted dan dapat di-Resume dari awal tanpa klaim byte resume. Riwayat selesai dipangkas dari lebih dari 200 menjadi 100 per batch; interrupted tetap dipertahankan oleh retensi dan Clear history. Retry/Resume mempertahankan jobId/baris yang sama. Inisialisasi gagal dapat dicoba ulang tanpa restart dan mempertahankan perubahan lokal. State memakai indeks jobId dan Resume dibagi batch 100 job. Persistensi v2 menyimpan delta per job, menggabungkan progress UI 200 ms dan disk 1 detik; upgrade v1 atomik, gagal upgrade tidak menghapus snapshot lama. Quota penuh sebelum transfer membuat job interrupted yang dapat di-Resume.
- [x] Chip Downloaded di Downloads menampilkan trek yang diunduh, dengan filter aset di SQLite sebelum rentang diambil. Collections, Favorites, Recents, dan detail playlist menampilkan trek streaming maupun download. Saat OS/browser melaporkan offline, queue melewati lagu tanpa file audio tersedia (download atau cache lengkap) dengan toast singkat; Play All memilih lagu tersedia dan queue kosong tidak berulang tanpa akhir.
- [x] Player membedakan loading awal, buffering, playing, paused dan error. Buffering mempertahankan posisi dan menampilkan spinner Play/Pause; watchdog memulihkan satu kali pada posisi terakhir setelah 15 detik tanpa kemajuan. Retry manual mempertahankan posisi setelah error.
- [x] Dalam 20 detik terakhir, satu lagu berikutnya di-resolve dan dibuffer maksimal 256 KiB. Kandidat mengikuti shuffle/repeat; perubahan antrean/mode, pause, offline atau seek menjauh membatalkannya. Prefix dipakai ulang saat playback, tanpa download penuh spekulatif.
- [x] Settings menyediakan Clear cache dengan progress dan retry, mempertahankan download offline serta preferensi cache, dan mencegah transfer cache lama memublikasikan ulang aset.
- [x] Remove from collections meminta konfirmasi dampak, menghapus download/cache/cover, status favorit dan seluruh relasi playlist, membatalkan job terkait dan mencegah transfer lama memublikasikan ulang aset. Riwayat dipertahankan.
- [x] Upgrade skema otomatis memasukkan favorit/isi playlist/download lama ke Collections tanpa memulihkan track yang sudah dihapus setelah upgrade.
- [x] Migrasi data YouTube lama yang dapat diulang, mempertahankan backup dan file eksternal asli.

- [x] Identitas `queueEntryId` per kemunculan, terpisah dari ID track; navigasi/remove/reorder/shuffle/session aman untuk sumber duplikat.
- [x] Kegagalan private/dihapus/dibatasi dipisahkan dari koneksi sementara. Resolve koneksi diulang maksimal sekali; Retry/Skip tersedia dan navigasi otomatis mengecualikan entry/sumber gagal agar tidak berulang.
- [x] Undo bernama di menu Resonance untuk mutasi katalog, queue, rencana download dan preferensi. Riwayat maksimal 50 langkah/24 jam; katalog persisten, state UI selama sesi. Aset eksplisit yang dihapus ditampung sementara agar audio/cover dapat dipulihkan; maintenance membersihkannya setelah kedaluwarsa atau batas audio 1 GiB tercapai. Jika audio sudah dilepas, Undo tetap memulihkan katalog/relasi tanpa mengklaim offline. Intent filesystem persisten memulihkan Undo yang terputus sebelum commit. Play/Next/seek/volume dan perubahan otomatis tidak dicatat.
- [x] Ekspor/impor JSON katalog tanpa audio: Collections/favorit/metadata/playlist, validasi penuh sebelum transaksi merge, mempertahankan download lokal dan satu Undo untuk impor.
- [x] Check/Repair storage mencocokkan database, manifest dan file dengan SHA-256; pemulihan manifest/orphan valid dan pencabutan availability file hilang/rusak tanpa menghapus koleksi. Transfer parsial dilaporkan, dilanjutkan melalui antrean download dari awal. Audit memakai batch 32 aset, hashing tanpa mutex aset/transaksi, progress dan Cancel. Repair memvalidasi ulang generasi/JSON/stat file, melewati aset berubah atau writer sibuk, dan menyediakan Undo per batch yang sudah commit.

### Phase 4: Pilot Android

- [ ] Sinkronisasi katalog dan aset antarperangkat.
- [x] APK debug Android ARM64 dapat dibangun dan dipasang di perangkat fisik.
- [x] Resolver NewPipe bawaan APK untuk Explore, streaming, dan unduhan YouTube. Teruji pada Galaxy A35 ARM64 dengan Android 16.
- [ ] Playback latar belakang dan kontrol media Android serta validasi APK rilis.
- [ ] Packaging Linux.

## 3. Persyaratan nonfungsional

- Operasi database, hashing, filesystem dan pembacaan cover berjalan di blocking pool atau I/O async; tidak memuat seluruh katalog ke frontend.
- Sesi playback mempertahankan antrean, posisi, volume, shuffle/repeat dan riwayat Previous setelah reload. Reload melanjutkan sesi aktif. Pembukaan aplikasi baru memulihkan sesi paused. Antrean besar disimpan asinkron di IndexedDB dan dipulihkan bersama checkpoint pada revisi yang sama, tanpa URL sementara atau path privat.
- Collections/Downloaded/Favorites/detail playlist mengambil maksimal 200 track per halaman; riwayat 100 terbaru. Saat pengguna memutar atau mengantrekan seluruh playlist, aplikasi membaca semua track dalam satu snapshot sesuai urutan playlist.
- Halaman yang sudah tampil dipertahankan selama query berikutnya. Respons lama diabaikan setelah query atau halaman berubah. Edit/favorit/download mempertahankan scroll di seluruh daftar; hanya pencarian, sorting dan perpindahan halaman meresetnya.
- Breakpoint uji: 320, 375, 768, 1024 dan 1920 px. Minimum full 320 x 480, mini 320 x 260; ukuran awal mini 520 x 280.
- Audio immutable; metadata disimpan di SQLite. Nama direktori sumber harus aman untuk ID YouTube yang berbeda kapitalisasinya di Windows.
- Target startup < 1 detik belum terpenuhi pada seluruh sampel: aplikasi terpasang dengan katalog 100.000 track mencatat p50 725 ms dan maksimum 1.546 ms. Private working set gabungan Tauri dan seluruh proses WebView2 p50 109,39 MiB, maksimum 117,19 MiB; metrik ini berbeda dari total commit/working set bersama dan bukan jaminan batas RAM 120 MB. Pengujian fungsi bukan jaminan frame time.

## 4. Verifikasi

Validasi lokal Windows pada 17–18 November 2026:

| Pemeriksaan        | Hasil dan cakupan                                                                                                                                                                                                        |
| ------------------ | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| Svelte/TypeScript  | 0 error, 0 warning                                                                                                                                                                                                       |
| Vitest             | 178 tes unit/komponen/IPC lulus, termasuk navigasi tersimpan, konektivitas berdasarkan permintaan, retry job yang sama, preview backup dan pembaruan terverifikasi |
| Playwright         | 127 tes integrasi lulus pada satu run penuh, ditambah dua regresi navigasi playlist/Explore pada 375 dan 1024 px; dua benchmark opt-in dilewati pada run rutin. Termasuk 100.000 track dan lima breakpoint |
| Rust deterministik | 89 tes SQLite/filesystem/proxy/extractor lulus, termasuk backup konsisten dengan WAL, retensi snapshot, preview restore dan penolakan signature rusak/versi yang diubah |
| Java bundled       | 1 tes bridge NewPipe, termasuk path instalasi Windows dengan spasi                                                                                                                                                       |
| YouTube live       | 3 tes pencarian/resolusi, cache lengkap dan pemulihan, download immutable dengan cover serta pemakaian offline                                                                                                           |
| Build tools        | 8 tes checksum, archive traversal, isolasi workspace, cleanup, profil pengujian, pelepasan referensi audio probe dan persiapan manifest rilis lulus |
| Build produksi     | Adapter-static berhasil; installer produksi NSIS x64 versi 0.1.1, 139,15 MiB, tanpa fitur test-tools |
| Format dan lint    | rustfmt dan Clippy dengan warnings sebagai error                                                                                                                                                                         |

Tes browser memakai fixture IPC dan HTMLAudioElement dengan WAV nyata. Tes native menggunakan SQLite/filesystem/subprocess dan server HTTP loopback nyata dalam direktori temporer. Tes ini tidak menyatakan coverage 100%.

Audit arsitektur 19 November 2026 memverifikasi 182 tes Vitest, 131 tes integrasi Playwright, dua benchmark browser opt-in, 93 tes Rust deterministik, satu tes bundel NewPipe, tiga tes YouTube live, dan delapan tes build tools. Svelte check, build frontend produksi, rustfmt, dan Clippy juga lulus. Smoke test Tauri/WebView2 pada profil Windows sementara memverifikasi startup, mutasi melalui IPC, penolakan proses kedua pada profil yang sama, dan pembukaan kembali katalog setelah penghentian paksa. Pengukuran aplikasi terpasang, installer Windows bersih, dan soak panjang di bawah berasal dari pengujian sebelumnya.

Pemeriksaan frontend memakai salinan `src`, `tests`, dan `tools` agar helper browser yang diimpor juga diperiksa tipenya tanpa mengubah workspace dev. Regresi penghapusan satu lagu menguji pembatalan rencana download, penolakan enqueue terlambat, satu event Undo, kegagalan awal IndexedDB dan retry, serta retensi pembatalan setelah reload browser.

Paket terbaru: `src-tauri/target/installer/x86_64-pc-windows-msvc/release/bundle/nsis/Resonance_0.1.1_x64-setup.exe`, SHA-256 `800DBAE4D29A95BCCA2E1A3329FBF9AF7F104A19ED038F057B2D52BFEB30D152`. Log build: `.svelte-kit/production-installer-0.1.1.log`. Target installer terpisah menjaga executable soak yang sedang berjalan tetap utuh.

Tes native memakai target eksplisit `x86_64-pc-windows-msvc` agar tidak menimpa executable dev pengguna. Frontend pengujian diisolasi dari workspace dev. Prebundle adapter Tauri dan ikon mencegah reload optimizer saat route pertama dibuka.

Benchmark aplikasi terpasang dijalankan melalui native IPC nyata. Pengujian playback dua jam selesai tanpa error. Installer produksi berhasil dipasang pada akun biasa di Windows bersih; cakupan dan batas pengujian VM dijelaskan di bawah. Build Linux dan eksekusi CI remote belum divalidasi. Lihat [verifikasi pilot Android](ANDROID_PILOT.md) untuk pengujian perangkat fisik.

## 5. Benchmark dan pengujian ketahanan

Pengukuran lokal 14 November 2026, Windows x64, Intel Core i7-13650HX (20 logical cores). Angka merupakan hasil satu sesi, bukan batas performa CI. Server dev dan proses latar tetap berjalan. Lima sampel tidak cukup untuk menjamin persentil produksi; p95 pada lima sampel di bawah adalah sampel terlama.

### Aplikasi terpasang: native IPC dan seluruh proses WebView2

Release dengan fitur pengujian `test-tools` dipaketkan dan diinstal di lokasi terpisah. Katalog SQLite berisi 100.000 track. Setiap sampel meluncurkan proses baru pada profil pengujian yang sama; sampel pertama memakai cache WebView baru, berikutnya hangat. Ini bukan cold boot Windows.

| Pengukuran, lima sampel                              | p50        | p95/maksimum |
| ---------------------------------------------------- | ---------- | ------------ |
| Spawn proses sampai Collections terisi dan tergambar | 724,89 ms  | 1.546,49 ms  |
| Klik favorit melalui native IPC sampai tergambar     | 35,00 ms   | 38,90 ms     |
| Pencarian sampai tergambar, termasuk debounce        | 179,30 ms  | 246,40 ms    |
| Query halaman melalui native IPC                     | 11,10 ms   | 22,10 ms     |
| Private working set seluruh pohon proses             | 109,39 MiB | 117,19 MiB   |

Pohon proses mencakup Tauri dan semua turunan WebView2 (7–8 proses). Tidak ditemukan error atau long task pada lima sampel. Jumlah working set mentah sekitar 365 MiB dapat menghitung halaman bersama berulang; private commit sekitar 220 MiB adalah metrik lain. Karena [WebView2 memakai beberapa proses](https://learn.microsoft.com/en-us/microsoft-edge/webview2/concepts/performance), angka satu proses saja tidak mewakili aplikasi. Pengukuran ini tidak membuktikan batas total RAM 120 MB atau startup selalu di bawah satu detik.

Runner menolak executable produksi sebelum launch. Override profil, identitas aplikasi dan direktori WebView hanya tersedia ketika fitur `test-tools` dibangun, sehingga benchmark tidak memakai katalog pengguna. Hasil mentah: `.svelte-kit/native-app-benchmark.json`.

### Browser: penelusuran long task dan antrean 10.000 download

CPU profiling mereproduksi long task lama 296 ms hingga 331 ms. Hotspot terbesar berasal dari fixture pengujian: membuat collator pada setiap perbandingan sorting dan menyalin seluruh katalog. Fixture kini memakai ulang `Intl.Collator` dan hanya membuat salinan track yang berubah. Aplikasi native tetap mengambil maksimal 200 track per halaman.

| Browser, lima context baru       | p50       | p95/maksimum |
| -------------------------------- | --------- | ------------ |
| Katalog 100.000 track siap       | 990,50 ms | 1.031,10 ms  |
| Pencarian sampai tergambar       | 190,80 ms | 199,40 ms    |
| Favorit sampai tergambar         | 32,70 ms  | 33,10 ms     |
| Downloads 10.000 job siap        | 855,50 ms | 990,30 ms    |
| Retry download sampai tergambar  | 13,30 ms  | 32,40 ms     |
| Cancel download sampai tergambar | 30,90 ms  | 31,40 ms     |

Benchmark katalog masih mencatat 10 long task, p50 85 ms dan maksimum 89 ms; ini belum merupakan bukti rendering 60 fps. Heap katalog sekitar 25,18 MiB dan DOM 1.282 node. Benchmark Downloads memakai IndexedDB nyata, 1.000 event progress per sampel, retry/cancel, Resume All dan navigasi; tidak ada long task pada lima sampel, heap 15,82–17,43 MiB. Progress pertama tampil setelah 214–242 ms, termasuk throttle UI 200 ms. Transfer native pada benchmark browser disimulasikan; hasil browser bukan pengukuran IPC end-to-end.

Laporan: `.svelte-kit/browser-benchmark.json`, `.svelte-kit/downloads-benchmark.json`; profil CPU `browser-cpu-*.json` dan `downloads-cpu-*.json` di direktori yang sama.

Pengulangan saat audit arsitektur pada 19 November 2026 mencatat median 909 ms hingga Collections siap, 197 ms dari input pencarian hingga hasil tampil, dan 33 ms dari klik favorit hingga perubahan tampil. Long task terpanjang 68 ms pada lima sampel katalog 100.000 track. Pada lima sampel Downloads dengan 10.000 job, median siap 848 ms, median Retry hingga perubahan tampil 7 ms, dan tidak ada long task. Pengukuran menggunakan fixture IPC yang sama dan IndexedDB nyata untuk Downloads. Laporan dan profil CPU audit berada di `.svelte-kit/architecture-audit-20261119/`.

#### Penulisan antrean Playback saat metadata berubah

Benchmark Chromium memakai IndexedDB nyata, 5.000 entri antrean, dan lima sampel per skenario. Delapan perubahan beruntun menyentuh delapan chunk berselang sekitar 10 ms. Pengukuran selesai ketika checkpoint perubahan terakhir tersimpan. IPC native disimulasikan.

| Skenario | Entri ditulis sebelum | Entri ditulis sesudah | Median dari edit terakhir hingga commit |
| --- | ---: | ---: | ---: |
| Satu edit metadata | 5.000 | 200 | 25,7 → 5,6 ms |
| Delapan edit metadata | 20.000–25.000 | 1.600 | 27,2 → 5,4 ms |

Perubahan metadata sekarang hanya menulis chunk yang berubah. Tes integrasi membatalkan transaksi setelah penulisan chunk dijadwalkan dan memverifikasi pemulihan snapshot sebelumnya. Benchmark tidak merekam long task di kedua versi. Laporan sebelum dan sesudah tersimpan di `.svelte-kit/stage4-verification/playback-queue-before.json` dan `playback-queue-after.json`.

### Baseline backend terpisah

Baseline debug build, cache OS hangat, 20 sampel; tidak dijumlahkan dengan angka browser atau aplikasi terpasang:

| Pengukuran                                       | p50      | p95      |
| ------------------------------------------------ | -------- | -------- |
| Native: buka katalog dan query 200 track pertama | 85,52 ms | 91,51 ms |
| Native: pencarian FTS                            | 21,09 ms | 22,48 ms |
| Native: mutasi favorit persisten                 | 39,30 ms | 75,77 ms |
| Native: halaman terakhir 200 track               | 17,76 ms | 19,50 ms |

Baseline sebelum koneksi query dipakai ulang: buka katalog/halaman pertama p50 427,10 ms dan halaman terakhir 371,45 ms. Setelah perbaikan masing-masing 85,52 dan 17,76 ms. Mutasi favorit memiliki variasi disk yang lebih besar (maksimum 143,71 ms), sehingga tidak diklaim sebagai perbaikan setiap interaksi.

Ulangi dari PowerShell di root repository, tanpa benchmark lain bersamaan:

```powershell
$env:RESONANCE_NATIVE_BENCHMARK = Join-Path (Get-Location) '.svelte-kit/native-benchmark.json'
cargo test --locked --manifest-path src-tauri/Cargo.toml --features test-tools --target x86_64-pc-windows-msvc --test managed_library migration_is_idempotent_and_queries_are_bounded_and_indexed -- --nocapture
Remove-Item Env:RESONANCE_NATIVE_BENCHMARK
$env:RESONANCE_BENCHMARK = '1'
npx playwright test tests/browser/performance.spec.ts --workers=1
Remove-Item Env:RESONANCE_BENCHMARK
```

Perintah benchmark aplikasi terpasang dan soak tersedia di [README](../README.md). Pengujian disk penuh memakai SQLITE_FULL asli melalui `max_page_count` dan injeksi ENOSPC/ruang tersedia; disk pengguna tidak sengaja dipenuhi.

### Verifikasi installer Tahap 4 di Windows host

Pada 22 November 2026, installer NSIS x64 0.1.1 untuk verifikasi Tahap 4 terpasang dengan exit code 0. Paket memakai `test-tools`, identitas installer terpisah, dan profil SQLite/WebView2 temporer. SHA-256 paket `927595207569E61C13787AED01C2EC0D37FBA10FCA41B4E846EEAD9829D95A0B`.

Smoke test memverifikasi diagnostik yt-dlp, NewPipe, dan FFmpeg, 15 baris hasil Explore langsung, playback YouTube dengan cache nonaktif, serta download yang selesai dalam 16,58 detik termasuk pemeriksaan daftar Downloaded. Setelah tutup dan buka lagi, antrean pulih paused, riwayat download tetap tersedia, dan audio offline dapat diputar dengan sinyal konektivitas WebView dikendalikan oleh pengujian. Fixture YouTube yang digunakan adalah `jNQXAC9IVRw`.

Dalam run terpisah, proses aplikasi dihentikan paksa saat playback. Sesi dipulihkan pada proses baru dalam keadaan paused, tombol Play melanjutkan audio, dan run 1,59 menit selesai tanpa error.

Tombol media global Windows Play/Pause berhasil memutar dan menjeda audio. Tombol Close dengan perilaku Hide to Tray berhasil menyembunyikan window sambil mempertahankan proses yang sama. Pembukaan ulang dari tray belum terverifikasi karena otomasi tidak menemukan kontrol untuk menampilkan ikon tersembunyi Windows.

Pilot soak memutus koneksi CDP selama 2,02 menit dan mengambil 12 sampel pohon proses Windows. Playback menyelesaikan empat track dengan 12 perpindahan rute dan tanpa error. Private working set berkisar 125,89–141,87 MiB dan private commit 224,02–313,79 MiB, mencakup aplikasi dan proses turunannya termasuk WebView2. Durasi ini memverifikasi metode pengambilan sampel. Soak dua jam, perubahan perangkat audio, sleep–resume, dan upgrade versi belum dijalankan ulang pada build Tahap 4 ini.

Laporan lokal berada di `.svelte-kit/stage4-verification/` dengan nama `windows-installation.json`, `windows-installed-smoke.json`, `windows-forced-restart.json`, `windows-desktop-smoke.json`, dan `windows-detached-soak.json`.

### Ketahanan dan Windows bersih pada build sebelumnya

Soak aplikasi terpasang selesai selama 120,37 menit: 239 perpindahan halaman melalui delapan halaman, 723 event audio dan tanpa error. Pengujian memakai tiga audio WAV immutable melalui proxy native, sinyal offline–online, pengambilan RAM berkala dan penghentian paksa di menit ke-60; antrean pulih dalam keadaan paused dan dapat dilanjutkan melalui Play. Satu download YouTube nyata selesai dalam 21,16 detik ketika playback tetap berjalan. WAV dan sinyal konektivitas terkontrol tidak mewakili streaming CDN dua jam atau pemutusan jaringan OS. Laporan: `.svelte-kit/native-soak.json` dan `.svelte-kit/native-soak-download.json`.

Pengukuran RAM pada run tersebut terkontaminasi probe yang menahan referensi audio lama dan buffering CDP Network; angka pertumbuhannya tidak dipakai sebagai bukti kebocoran memori aplikasi. Probe kini memakai `WeakSet` untuk audio yang pernah diamati dan melepas audio yang sudah tidak mempunyai sumber. Perbaikannya diuji dengan 2.000 pergantian audio dan audio browser nyata.

Skrip soak tidak mengaktifkan perekaman Network tambahan, tetapi pemeriksaan dependensi Playwright 1.65.0 menemukan bahwa koneksi CDP-nya tetap mengirim `Network.enable`. Perilaku ini juga terlihat pada [sumber Playwright](https://github.com/microsoft/playwright/blob/main/packages/playwright-core/src/server/chromium/crNetworkManager.ts). [CDP menyediakan buffer payload untuk pelacakan Network](https://chromedevtools.github.io/devtools-protocol/tot/Network/#method-enable), sehingga hasil commit memori masih mencakup overhead instrumen ini. Perbaikan referensi audio tidak membuat pengukuran RAM bebas instrumen; kenaikan commit saja belum membuktikan kebocoran aplikasi. Heap, DOM dan jumlah audio aktif dicatat terpisah tanpa memaksa garbage collection.

Run terpisah dengan probe yang diperbaiki selesai selama 20,20 menit: 40 perpindahan halaman, 124 event audio, tanpa error, termasuk penghentian paksa dan pemulihan paused di menit ke-10. Empat sampel pohon proses mencatat private working set 135,45–174,13 MiB dan private commit 225,18–267,80 MiB. Sampel baca-saja menjelang akhir mencatat heap JavaScript 5,32 MiB, 1.487 DOM node dan satu referensi audio aktif, tanpa memaksa garbage collection. Restart di tengah run dan durasi pendek membuat hasil ini belum cukup untuk membuktikan kestabilan RAM jangka panjang; proses dev dan instalasi VM berjalan bersamaan. Laporan: `.svelte-kit/native-soak-clean.json` dan `.svelte-kit/native-soak-clean-memory.json`.

Pengulangan panjang dengan probe audio yang diperbaiki selesai pada 18 November 2026 pukul 00.24 waktu lokal: **120,15 menit, 237 perpindahan halaman, 717 event audio, 30 pemeriksaan sinyal offline dan nol error**. Penghentian paksa di pertengahan run memulihkan queue, track aktif, volume dan repeat; Play melanjutkan playback yang dipulihkan paused. Katalog awal berisi 1.000 track. Satu download YouTube nyata melalui IPC native selesai dalam 53,38 detik sambil playback tetap berjalan dengan readyState 4; audio, cover dan manifest tersimpan, sehingga katalog menjadi 1.001 track. Pemeriksaan ini bukan uji daftar job melalui UI atau streaming CDN dua jam.

Run tersebut memakai executable release native dengan fitur `test-tools`, versi 0.1.0, SHA-256 `7D600CBB363D7CDAC1F2AAD8FD49A2BEC1D859D8F3DF85AB49F71E227332E601`, pada profil temporer terisolasi. Executable dibangun sebelum perubahan backup, diagnostik dan updater terbaru; hasil ini tidak dianggap soak seluruh fitur pada installer produksi 0.1.1. Installer terbaru diuji terpisah di VM. Laporan: `.svelte-kit/native-soak-20261117-long.json`, `-long-download.json`, `-long-memory.json` dan `-long-analysis.json` pada direktori yang sama.

Dua belas sampel memori diambil untuk setiap proses aplikasi sebelum dan setelah restart. Angka berikut menjumlahkan `tauri-app.exe` dan seluruh proses `msedgewebview2.exe`; subprocess extractor dihitung terpisah.

| Proses selama soak | Private working set min–maks | Private commit awal → akhir |
| ------------------ | ---------------------------- | --------------------------- |
| Sebelum restart    | 80,98–124,88 MiB             | 224,26 → 318,13 MiB         |
| Sesudah restart    | 99,27–143,09 MiB             | 214,51 → 321,93 MiB         |

Total commit pohon proses termasuk Java/yt-dlp/conhost sempat mencapai 529,73 MiB. Tujuh sampel heap setelah restart mencatat 5,04–6,86 MiB, DOM 1.574–1.987 node dan satu audio bersumber aktif. Sampel terakhir, 75 detik sebelum selesai, mencatat heap 6,29 MiB, DOM 1.609 node dan 91 listener; dua elemen audio teramati, salah satunya sudah tidak mempunyai sumber. Dua sampel terakhir memakai WebSocket CDP baca-saja tanpa mengaktifkan Network tambahan dan tanpa memaksa garbage collection, tetapi koneksi Playwright utama tetap mempunyai overhead Network yang dijelaskan sebelumnya. Kenaikan private commit belum terisolasi dari overhead ini, restart membatasi setiap masa hidup proses sekitar satu jam, dan VM berjalan bersamaan. Hasil ini memvalidasi ketahanan fungsi pada skenario tersebut, bukan bukti tidak ada kebocoran memori atau batas RAM 120 MB.

Windows 11 Enterprise Evaluation resmi, build 26300.9457, dipasang di QEMU dengan disk virtual dan dua perangkat audio virtual. Profil dan perangkat guest terpisah dari katalog serta perangkat audio host. Virtualisasi WHPX gagal saat boot; pengujian memakai TCG dan tidak dipakai sebagai benchmark performa. QEMU beserta disk pengujian berada di `../resonance-test-vm`, di luar repository.

Pada pemasangan awal, installer produksi NSIS 138,85 MiB berhasil dipasang pada akun biasa tanpa Java atau yt-dlp di PATH, dengan exit code 0. Resources terpasang berisi adapter yang dibundel; FFmpeg dan bridge NewPipe dapat dijalankan. Aplikasi menerima satu track ke Collections/favorit dan playlist. Antrean download yang sedang resolve dipulihkan sebagai interrupted setelah proses aplikasi dimatikan paksa dan dapat di-Resume, tanpa membuat baris job baru.

Pemasangan awal memakai paket 0.1.0 dengan SHA-256 `B9863EBA34B69E9D214FAF6574ECD96B5A916C285D0EDCD0AD757BD2F00558A5`. Pada 17 November 2026, instalasi tersebut ditingkatkan ke installer produksi 0.1.1 dengan SHA-256 `800DBAE4D29A95BCCA2E1A3329FBF9AF7F104A19ED038F057B2D52BFEB30D152`. Versi native dan executable terpasang sama-sama melaporkan 0.1.1. Satu koleksi, download, favorit, playlist dan queueEntryId tetap ada; backup pre-migration SQLite dan daily JSON terbentuk. Updater produksi sengaja belum aktif tanpa kunci publik maintainer dan aset rilis bertanda tangan; pengujian upgrade ini menjalankan installer lokal, bukan kanal update produksi. Laporan: `.svelte-kit/guest-upgrade-catalogue-20261117.json` dan `../resonance-test-vm/results/after-hibernate011-20261117.json`.

Resolve di guest tetap gagal karena kedua extractor melewati batas 90 detik, meskipun pemeriksaan HTTPS YouTube/Microsoft berhasil dan RAM guest masih tersedia. Penyebab timeout belum dipastikan; hasil tiga tes YouTube live pada host tidak dianggap sebagai keberhasilan download di VM. Untuk pemeriksaan offline, satu audio YouTube yang sudah diunduh oleh aplikasi pada profil pengujian host disalin bersama cover dan manifest. Audit native memverifikasi hash dan memulihkan satu aset tanpa mengganti katalog; playback offline kemudian berhasil dan data favorit/playlist tetap ada. Ini menguji pemulihan aset dan playback, bukan download end-to-end di guest.

Close dengan perilaku Hide to Tray berhasil menyembunyikan window sambil mempertahankan proses; menu native tray **Open Resonance** membukanya kembali. Perilaku Quit juga berhasil dijalankan. Pengiriman `VK_MEDIA_PLAY_PAUSE` melalui user32 pada guest mengubah Pause menjadi Play dan kembali menjadi Pause; pemeriksaan ini diulang dan lulus setelah upgrade 0.1.1. Setelah adaptor jaringan virtual guest diputus selama 20 detik lalu disambungkan kembali, audio offline tetap playing dengan readyState 4 dan tanpa error. Reboot OS selesai setelah pembaruan Windows; aplikasi dapat dibuka kembali dengan katalog dan download yang tetap utuh. Laporan: `.svelte-kit/guest-tray-verified-20261117.json`, `.svelte-kit/guest-media-keys-upgrade011-20261117.json` dan `../resonance-test-vm/results/start-after-recovery-20261117.json`.

Pergantian default output dari USB Audio ke High Definition Audio dan kembali diuji melalui dialog Sound Windows. Setelah default USB dicabut melalui QMP saat playback, elemen audio tetap playing, readyState 4 dan tanpa error; perangkat kemudian dipasang kembali. Backend audio VM menggunakan output senyap, sehingga hasil ini memverifikasi mesin playback dan pemulihan perangkat virtual, bukan keterdengaran suara, Bluetooth atau driver perangkat fisik. Laporan: `.svelte-kit/guest-audio-switch-20261117.json` dan `.svelte-kit/guest-audio-unplug-20261117.json`.

Hibernasi Windows pada versi 0.1.1 juga selesai: guest mati ke S4, dinyalakan kembali, dan proses aplikasi dengan PID serta `performance.timeOrigin` yang sama pulih. Antrean dan posisi 7,02 detik tetap ada; playback pulih paused dan dapat dilanjutkan melalui Play dengan readyState 4 tanpa error. Guest melaporkan S0/S1/S2/S3 tidak tersedia, sehingga hibernasi ini tidak dianggap pengganti validasi Modern Standby atau S3 pada perangkat fisik. Laporan: `.svelte-kit/guest-hibernate-before-20261117.json`, `.svelte-kit/guest-hibernate-after-20261117.json`, `.svelte-kit/guest-hibernate-play-20261117.json` dan `../resonance-test-vm/results/hibernate011-20261117.json`.

Ekspor diagnostik pada aplikasi terpasang 0.1.1 berhasil dalam 39,06 detik pada VM TCG, termasuk pemeriksaan versi tool aktual. Waktu ini merupakan pengujian fungsi di lingkungan emulasi, bukan benchmark respons desktop. Laporan: `.svelte-kit/guest-diagnostics-export-20261117.json`.

Defender guest sebelumnya mendeteksi perintah bootstrap tambahan pengujian (`cmd` yang mengunduh dan menjalankan runner PowerShell) sebagai `Trojan:Win32/ClickFix.SIA`. Detail deteksi yang diperiksa menunjuk ke command line bootstrap, bukan executable Resonance atau resource installer. Bootstrap tersebut tidak digunakan lagi; proteksi Defender tidak dinonaktifkan. Pengujian lanjutan memakai runner lokal yang sudah terpasang dan input melalui QMP. Laporan fungsi aplikasi berada di `.svelte-kit/guest-*.json`; laporan installer, tangkapan layar deteksi dan pengendali VM berada di `../resonance-test-vm`.
