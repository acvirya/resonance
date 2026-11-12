# Project Specification: Resonance

## 1. Produk dan cakupan

Resonance adalah pemutar musik desktop yang berfokus pada YouTube dan YouTube Music. Semua audio berasal dari streaming atau download YouTube; aplikasi tidak lagi mengindeks folder musik eksternal. Satu track memiliki ID video dan dapat memiliki path aset offline secara bersamaan.

Implementasi desktop sampai Phase 3 tersedia. Persyaratan library terbaru menggantikan rancangan lama berupa pemutar file lokal, scanner folder dan editor tag fisik. Petunjuk penggunaan/build ada di [README](../README.md); keputusan penyimpanan dan alur data ada di [ARCHITECTURE.md](ARCHITECTURE.md).

## 2. Fitur

### Phase 1: Collections terkelola dan playback

- [x] Collections eksplisit: Add to collections tidak memerlukan download atau favorit.
- [x] Identitas kanonis `youtube:<video ID>`; streaming dan download tidak membuat track duplikat.
- [x] Katalog SQLite persisten dengan paging maksimal 200 track, indeks sorting dan pencarian judul/artis/album melalui FTS.
- [x] Play, pause, resume, stop, seek, volume, mute, queue, next/previous, shuffle dan repeat.
- [x] Playlist dengan overview, pencarian nama, detail, pin, cover otomatis/ikon/warna dan batch Queue Next/Last.
- [x] Collections sebagai induk: Favorite, Add to playlist dan Download otomatis menambah keanggotaan; Unfavorite dan Remove from playlist mempertahankannya. Streaming, queue dan riwayat tidak menambahkan Collections.
- [x] Submenu playlist dengan pencarian dan checkbox keanggotaan; baris track hanya menyediakan tombol Favorite dan menu aksi.
- [x] Satu badge pasif 10 px di kanan atas judul pada daftar, queue dan player (termasuk mini), tetap terlihat setelah elipsis: ikon Library untuk anggota, diganti centang abu-abu untuk download offline; tanpa indikator di luar Collections. Status mengikuti perubahan tanpa reload; cache playback saja tidak dianggap offline.
- [x] Home untuk rekomendasi mendatang; Library sebagai hub Recents, Collections, Favorites dan Playlists. Collections menggantikan nama halaman Library lama. Empat navigasi utama Home/Explore/Library/Settings memakai bottom bar mobile tanpa burger menu, serta rail/sidebar desktop.
- [x] UI responsif, virtual list, scrollbar khusus, toast error dan spinner persiapan audio pada tombol Play.
- [x] Cover memakai sidecar lokal/metadata Music dengan fallback ke thumbnail video yang sama; sumber gagal tidak diulang saat metadata lain berubah. Jika semua gambar gagal, placeholder menjaga layout di daftar, queue, playlist dan seluruh mode player.
- [x] Player bar ringkas di bawah 768 px: informasi lagu, badge, Favorite mulai 375 px dan Play/Pause. Tablet mulai 768 px memakai layout desktop dengan playback di tengah tanpa expanded player. Mobile mendukung swipe seluruh bar; panel penuh dimulai dari atas dan scrollable, dengan header/menu aksi, cover, informasi dengan Favorite/queue berdampingan, seekbar, lalu playback. Volume tersedia di Settings dan tersinkron langsung dengan player; expanded tidak menampilkan volume. Swipe turun saat berada di atas, Back atau Esc menutup panel. Slider volume bar maksimal 128 px; mini desktop tetap terpisah.
- [x] Drawer mobile muncul dari bawah dengan indikator drag turun; desktop dari samping, di bawah title bar. Queue terbuka di atas expanded player tanpa menutupnya; klik luar/Esc atau drag turun menutup drawer dan mengembalikan fokus ke tombol queue pada player yang sama. Queue menyediakan pencarian judul/artis/album yang bertahap dan virtualisasi, clear berupa ikon trash, tanpa tombol X header; indeks antrean tetap benar setelah filter.

### Phase 2: Metadata dan kontrol desktop

- [x] Metadata YouTube Music berdasarkan ID video yang sama; pengayaan hasil Explore secara progresif.
- [x] Judul sumber (`rawTitle`) terpisah dari judul musik yang dapat diedit; judul Music diprioritaskan, dengan fallback judul video. Uploader/channel tidak disimpan atau dijadikan artist. Artist kosong ditampilkan sebagai Unknown Artist. Migrasi menjaga edit pribadi dan pencarian terindeks.
- [x] Editor metadata katalog hanya untuk anggota Collections, dengan validasi native; perubahan hanya di database, tidak menulis tag atau mengubah SHA audio.
- [x] Cover offline sebagai sidecar di folder aset yang sama.
- [x] Global media keys, tray, mini player always-on-top dan notifikasi saat tidak fokus.
- [x] Title bar custom dengan menu mini/full, minimize/maximize/restore/close, drag dan double-click maximize.
- [x] Preferensi Close/Alt+F4: Hide to Tray (default) atau keluar aplikasi.

### Phase 3: Integrasi online dan aset offline

- [x] Search selalu YouTube Music dan YouTube tanpa API resmi/API key, fallback otomatis, deduplikasi dan hasil parsial jika satu katalog gagal.
- [x] yt-dlp dan NewPipe berlomba untuk resolusi stream valid pertama; pembatalan provider lain dan retry playback melalui provider alternatif.
- [x] Seluruh tool/runtime dibundel, tanpa konfigurasi provider atau PATH pengguna.
- [x] Download format sumber ke penyimpanan internal: SHA-256 byte audio, manifest dan cover sidecar; tanpa konversi/tag injection.
- [x] Deduplikasi per video, termasuk unduhan bersamaan; promosi cache menjadi download di tempat. Aksi Download dinonaktifkan untuk lagu yang sudah tersedia offline.
- [x] Cache bersama persisten, aktif default, batas 500 track, 0 tanpa batas; LRU hanya menghapus aset cache, bukan download eksplisit.
- [x] Settings menyediakan Clear cache dengan progress dan retry, mempertahankan download offline serta preferensi cache, dan mencegah transfer cache lama memublikasikan ulang aset.
- [x] Remove from collections meminta konfirmasi dampak, menghapus download/cache/cover, status favorit dan seluruh relasi playlist, membatalkan job terkait dan mencegah transfer lama memublikasikan ulang aset. Riwayat dipertahankan.
- [x] Upgrade skema otomatis memasukkan favorit/isi playlist/download lama ke Collections tanpa memulihkan track yang sudah dihapus setelah upgrade.
- [x] Migrasi data YouTube lama yang dapat diulang, mempertahankan backup dan file eksternal asli.

### Phase 4: Belum diimplementasikan

- [ ] Sinkronisasi katalog dan aset antarperangkat.
- [ ] Build Android.
- [ ] Packaging Linux.

## 3. Persyaratan nonfungsional

- Operasi database, hashing, filesystem dan pembacaan cover berjalan di blocking pool atau I/O async; tidak memuat seluruh katalog ke frontend.
- Sesi playback mempertahankan antrean, posisi, volume, shuffle/repeat dan riwayat Previous setelah reload. Reload melanjutkan sesi aktif; pembukaan aplikasi baru memulihkan paused. Antrean besar disimpan asynchronous di IndexedDB, terpisah dari checkpoint kecil localStorage, tanpa URL sementara/path privat.
- Collections/Favorites/detail playlist mengambil maksimal 200 track per halaman; riwayat 100 terbaru. Play/queue seluruh playlist mengambil batch bertahap ketika diminta pengguna.
- Halaman yang sudah tampil dipertahankan selama query berikutnya. Respons lama diabaikan setelah query atau halaman berubah. Edit/favorit/download mempertahankan scroll di seluruh daftar; hanya pencarian, sorting dan perpindahan halaman meresetnya.
- Breakpoint uji: 320, 375, 768, 1024 dan 1920 px. Minimum full 320 x 480, mini 320 x 260; ukuran awal mini 520 x 280.
- Audio immutable; metadata disimpan di SQLite. Nama direktori sumber harus aman untuk ID YouTube yang berbeda kapitalisasinya di Windows.
- Startup < 1 detik dan RAM < 120 MB tetap target, belum hasil benchmark. Pengujian 100.000 track memvalidasi fungsi dan batas pemuatan, bukan jaminan frame time pada semua perangkat.

## 4. Verifikasi migrasi

Validasi lokal Windows untuk perubahan ini:

| Pemeriksaan        | Cakupan                                                                                                                                                                                                                                                                                                              |
| ------------------ | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Svelte/TypeScript  | 0 error, 0 warning                                                                                                                                                                                                                                                                                                   |
| Vitest             | 111 tes unit/komponen/IPC                                                                                                                                                                                                                                                                                            |
| Playwright         | 79 tes integrasi, termasuk pemulihan sesi/antrean 5.000 lagu, katalog 100.000 track, playlist 5.000 track, lima breakpoint, batas baris terakhir, scroll saat edit/favorit di lima tampilan, badge judul pendek/panjang, serta gesture/navigasi player, expanded scroll, menu Now Playing dan drawer/pencarian queue |
| Rust deterministik | 33 tes: katalog 100.000 track, identitas, migrasi berulang, aset immutable, deduplikasi/case safety, cache/promosi/LRU, penghapusan/race, manifest recovery, repair aset, provider dan proxy                                                                                                                         |
| Build tools        | 4 tes checksum, archive traversal, isolasi workspace dan cleanup                                                                                                                                                                                                                                                     |
| Java bawaan        | 1 tes lulus untuk classpath Windows dan folder dengan spasi                                                                                                                                                                                                                                                          |
| YouTube live       | 3 tes lulus: search/stream, cache CDN setelah restart, download SHA/cover dan reuse tanpa extractor                                                                                                                                                                                                                  |
| Format dan lint    | rustfmt dan Clippy dengan warnings sebagai error                                                                                                                                                                                                                                                                     |

Tes browser memakai fixture IPC dan HTMLAudioElement dengan WAV nyata. Tes native menggunakan SQLite/filesystem/subprocess nyata dalam direktori temporer. Tes live YouTube bersifat opt-in dan terpisah dari suite deterministik; hasil lama untuk konversi/tag/Rodio tidak berlaku bagi arsitektur baru. Script tes audio Rodio dihapus bersama engine lokal.

Installer debug NSIS Windows x64 dibuat sebagai verifikasi packaging. Instalasi di Windows bersih, perilaku tray/media keys/notifikasi OS, window manager dan Alt+F4 pada aplikasi terpasang tetap memerlukan uji manual. Build Android/Linux, release installer, benchmark startup/RAM dan eksekusi CI remote belum divalidasi. Tes tidak menyatakan coverage 100%.
