# Resonance

Pemutar musik desktop berbasis Tauri 2, Rust, Svelte 5 dan TypeScript, khusus YouTube dan YouTube Music. Pencarian dan pemutaran memakai extractor bawaan. Collections, favorit, playlist dan riwayat memakai satu identitas video yang sama untuk streaming maupun audio offline.

Spesifikasi fitur dan hasil verifikasi ada di [PROJECT_SPEC.md](docs/PROJECT_SPEC.md); alur penyimpanan, migrasi dan IPC ada di [ARCHITECTURE.md](docs/ARCHITECTURE.md). Android, Linux packaging dan cloud sync termasuk Phase 4.

Rencana Up Next berbasis karakteristik audio dan personalisasi ada di [RECOMMENDATION_PLAN.md](docs/RECOMMENDATION_PLAN.md).

## Menjalankan di Windows

Windows x64 membundel yt-dlp/EJS, Deno, FFmpeg/ffprobe, NewPipeExtractor dan Java runtime. Pengguna tidak perlu memasang tool, mengatur PATH, atau memilih provider. Resolusi stream menjalankan yt-dlp dan NewPipe bersamaan, memakai hasil valid pertama dan membatalkan permintaan lainnya. Metadata diambil dari YouTube Music berdasarkan ID video yang sama.

Prasyarat pengembangan: Node.js 24, npm, Rust stable, JDK 17+ untuk mengompilasi bridge, serta [prasyarat Tauri Windows](https://v2.tauri.app/start/prerequisites/) termasuk MSVC Build Tools, Windows SDK dan WebView2.

```powershell
npm ci
npm run tauri dev
```

Hook Tauri menjalankan `npm run tools:prepare`: mengunduh versi terkunci, memverifikasi SHA-256, mengompilasi bridge dan menyiapkan resource. Build berikutnya memakai cache. Tidak ada download dependensi saat startup aplikasi. Notices dan source bridge terdapat pada [THIRD_PARTY.md](tools/online/THIRD_PARTY.md) dan paket aplikasi.

`npm run dev` menyediakan preview frontend; penyimpanan, desktop dan integrasi YouTube memerlukan runtime Tauri.

## Penggunaan

1. Cari lagu di Explore. Pencarian selalu mencakup YouTube Music dan YouTube, mengutamakan hasil Music dan menghapus duplikat video. Metadata yang belum lengkap diperkaya tanpa menunggu playback.
2. Pilih **Add to collections** untuk menyimpan referensi lagu tanpa mendownload atau menjadikannya favorit. **Favorite** dan **Add to playlist** juga otomatis memasukkan lagu ke Collections. Unfavorite atau penghapusan dari playlist tetap mempertahankan lagu di Collections; streaming dan queue tidak menambahkannya.
3. Pilih **Download** untuk akses offline. Download otomatis menambahkan lagu ke Collections dan memakai aset cache yang sudah lengkap. Aksi Download dinonaktifkan jika lagu sudah tersedia offline, termasuk pada hasil Explore yang sama. Format asli stream dipertahankan tanpa konversi atau penyisipan tag. **Delete download** menghapus audio offline sambil mempertahankan Collections, favorit dan playlist.
4. **Remove from collections** meminta konfirmasi, lalu menghapus download, cache, cover, status favorit dan lagu dari semua playlist. Riwayat tetap tersimpan; pemutaran berikutnya kembali memakai internet.
5. Setiap baris lagu hanya menampilkan tombol Favorite dan **⋯**. Badge pasif 10 px menempel di kanan atas judul pada daftar, queue dan player, tetap terlihat setelah elipsis saat judul panjang. Ikon koleksi menandakan lagu sudah masuk Collections; jika tersedia offline, ikon diganti centang abu-abu. Lagu di luar Collections tidak memiliki indikator, dan cache playback saja tidak dianggap download offline. Menu **⋯** atau klik kanan menyediakan Add/Remove from collections, Download, Queue Next/Last, dan submenu Add to playlist dengan pencarian serta checkbox. **Edit Metadata** tersedia setelah lagu masuk Collections; perubahan tersimpan di database dan byte audio tidak berubah.
6. **Downloads** diakses melalui Library, tanpa pintasan terpisah di sidebar desktop. Chip **Downloaded** menjadi tampilan awal untuk daftar lagu offline, dengan pencarian, paginasi dan aksi lagu yang sama seperti Collections. Chip **Download History** menampilkan antrean persisten, progress, cancel dan retry. Menghapus riwayat tidak menghapus audio; Delete download mempertahankan lagu di Collections. Job terputus menjadi interrupted setelah restart; Resume memulai ulang transfer tanpa byte resume. Retry mempertahankan baris yang sama. Kegagalan awal IndexedDB dapat dicoba ulang tanpa restart dan Clear history mempertahankan job interrupted. **Download playlist** pada detail/menu playlist memasukkan seluruh lagu ke antrean, dengan maksimal dua transfer aktif. Playlists menampilkan cover, nama, jumlah lagu dan durasi. Detail menyediakan play all, rename, pin, hapus serta override ikon/warna cover. Klik kanan playlist untuk queue seluruh isinya. Sidebar menampilkan Pinned Playlists.
7. Settings mengatur urutan Collections, cache (aktif default, 500 lagu dan 5 GB; masing-masing 0 tanpa batas), volume yang tersinkron dengan player, menyediakan **Clear cache** untuk menghapus cache playback tanpa menghapus download offline, serta perilaku Close: Hide to Tray atau keluar aplikasi. Pemakaian cache, download, penampungan Undo, staging, database/jurnal, aset lain dan ruang disk tersedia ditampilkan terpisah, dengan tombol Perbarui. Download tersimpan di area internal aplikasi. Download/cache memerlukan cadangan ruang disk 256 MiB di luar kebutuhan transfer; kegagalan disk tidak menandai audio sebagai tersedia offline.
8. Klik nama Resonance di title bar untuk beralih antara full dan mini player. Kontrol kanan menyediakan Minimize, Maximize/Restore dan Close. Tray dan tombol media keyboard tetap tersedia.
9. Di bawah 768 px, player bar menampilkan informasi lagu, badge dan Play/Pause; Favorite ikut tampil mulai 375 px. Ketuk informasi lagu atau geser ke atas dari seluruh area bar untuk membuka player penuh. Panel dimulai dari atas dan bisa di-scroll: header Now Playing dengan menu **...**, cover, informasi lagu dengan Favorite dan queue berdampingan, seekbar, lalu playback. Volume dapat diatur di Settings. Geser turun dari seluruh panel saat scroll berada di atas, tombol kembali panel, Back atau Esc untuk menutupnya. Slider tetap dapat digerakkan tanpa membuka/menutup panel. Tablet mulai 768 px memakai layout desktop dengan playback di tengah dan tidak membuka panel penuh; badge dan Favorite tetap dekat informasi lagu. Volume dibatasi 128 px; mini player desktop tetap menyediakan kontrol lengkap.
10. Queue memiliki pencarian judul/artis/album dan tombol ikon hapus antrean. Drawer queue muncul dari bawah pada mobile, dari samping pada desktop, tetap di bawah title bar. Tutup dengan klik area luar atau Esc; pada mobile bisa menarik indikator ke bawah. Pencarian queue berjalan bertahap dan daftar tetap memakai virtualisasi.

Pilih banyak lagu dengan Ctrl/Meta, Shift untuk rentang, atau tekan lama pada layar sentuh. Toolbar pilihan menyediakan download, playlist baru/yang sudah ada, queue next/last, serta penghapusan download atau Collections. Setiap operasi kelompok menjadi satu Undo; penghapusan Collections menjelaskan dampaknya dan meminta konfirmasi. Pilihan berlaku untuk halaman hasil yang sedang dimuat.

Settings menyediakan **Check storage** untuk pemeriksaan SHA-256 dengan progress dan Cancel, lalu **Repair storage**. Audit tidak mengunci aset selama hashing; perbaikan bertahap memvalidasi ulang aset yang mungkin berubah. Cancel mempertahankan batch yang sudah selesai; tiap batch dapat di-Undo. Backup katalog melalui Export/Import mencakup Collections, favorit, metadata dan playlist tanpa audio.

Menu Resonance pada title bar menyediakan Undo untuk perubahan data manual. Audio yang dihapus ditampung maksimal 1 GiB, 50 langkah atau 24 jam; audio tertua dilepas saat batas tercapai. Setelah audio dilepas, Undo masih memulihkan katalog/relasi dan memerlukan download ulang untuk offline. Ruang sementara ini tampil sebagai Penampungan Undo.

Home (`/`) menjadi halaman awal untuk rekomendasi mendatang. Library (`/library`) berisi Recents, Collections (`/collections`, sebelumnya Library/All Tracks), Favorites, Playlists dan Downloads. Navigasi utama Home, Explore, Library dan Settings memakai bottom bar di bawah player pada layar <768 px, rail pada 768-1023 px, dan sidebar mulai 1024 px. Bottom bar disembunyikan saat expanded/mini player. Minimum jendela penuh 320 x 480; mini 320 x 260. Daftar memakai virtualisasi dan halaman maksimal 200 lagu; pencarian/sorting SQLite berjalan di blocking pool Rust. Koleksi sebelumnya tetap terlihat selama permintaan halaman berikutnya berlangsung. Edit metadata, favorit dan pembaruan download mempertahankan posisi scroll; pencarian, sorting dan perpindahan halaman membuka hasil dari atas.

Daftar offline Collections dipindahkan ke chip **Downloaded** pada Downloads; Collections tidak lagi menampilkan filter **Tersedia offline**. Filter tersebut tetap tersedia di Favorites, Recents dan detail playlist. Saat perangkat melaporkan offline, queue melewati lagu tanpa audio tersimpan dan memberi pemberitahuan singkat; cache lengkap juga dapat diputar selama masih tersedia. Player membedakan loading awal dan buffering dengan spinner pada Play/Pause tanpa mereset posisi. Koneksi macet dipulihkan satu kali setelah 15 detik tanpa kemajuan, lalu pengguna dapat mencoba ulang dari posisi terakhir. Dalam 20 detik terakhir, player menyiapkan satu lagu berikutnya sesuai shuffle/repeat dengan buffer awal maksimal 256 KiB; perubahan queue membatalkan persiapan.

Antrean, lagu terpilih, posisi playback, volume, shuffle dan repeat dipulihkan setelah reload atau pembukaan aplikasi berikutnya. Reload melanjutkan lagu yang sebelumnya sedang diputar; pembukaan aplikasi baru memulihkan sesi dalam keadaan pause. Stream diresolusi ulang saat diperlukan, sehingga URL sementara tidak disimpan. Antrean besar disimpan secara asynchronous di IndexedDB.

### Metadata Manager

Di **Settings → AI metadata**, simpan API key OpenRouter di penyimpanan kredensial sistem. Aktifkan **Auto-extract metadata** untuk mengantrekan lagu Collections yang masih kekurangan judul musik atau artis. Ekstraksi otomatis nonaktif secara bawaan. Anda tetap bisa meminta ekstraksi untuk satu lagu lewat **Edit Metadata → Extract with AI**.

Di **Library → Collections → Metadata Manager**, pilih model, provider, dan tingkat reasoning yang didukung. Tarif input, output, dan cache ditampilkan dalam USD per satu juta token. **Queue** menampilkan pekerjaan yang berjalan atau gagal. Di **Need Confirmation**, tinjau dan edit hasil sebelum menerapkan perubahan. **Extracted** menampilkan metadata yang sudah diterapkan. **Usage History** menampilkan biaya dan token yang dilaporkan OpenRouter untuk semua lagu atau satu lagu.

Ekstraksi mengirim judul dan deskripsi video sumber ke OpenRouter untuk mendapatkan judul dalam bahasa yang tercantum, nama performer, dan deskripsi konteks. Setelah Anda menyetujui hasil dari antrean otomatis, aplikasi mempertahankan field yang diedit manual. Ekstraksi lewat editor meminta konfirmasi sebelum mengganti field yang berhasil diekstrak. Anda dapat membatalkan perubahan dengan **Undo** dari menu Resonance. Di **Settings → Bahasa judul**, pilih bahasa utama dan bahasa cadangan untuk tampilan judul.

## Penyimpanan dan migrasi

Data tersimpan pada direktori lokal aplikasi Tauri, di bawah `music-library/`:

```text
music-library/
  downloads/youtube/<2 karakter source hash>/<SHA-256 ID YouTube>/
    <SHA-256 byte audio>.<format asli>
    cover.jpg atau cover.png
    manifest.json
  staging/
  undo/<change ID>/<source hash>/
  data/local.db
```

Source hash memakai ID video yang peka huruf besar/kecil, sehingga ID berbeda tetap aman pada filesystem Windows. Satu video memiliki satu aset audio per perangkat, dipakai bersama oleh download dan cache. Download eksplisit dipertahankan saat cache dibersihkan atau dinonaktifkan. Cover menjadi file pendamping; metadata berada di SQLite. Jangan mengedit isi direktori ini secara manual.

Saat pertama menjalankan versi ini, data YouTube lama di favorit, riwayat, playlist dan snapshot koleksi dimigrasikan. Download lama disalin ke penyimpanan internal jika sumber YouTube dapat dikenali. Cache lama milik aplikasi dipindahkan. File lokal eksternal tidak lagi menjadi koleksi dan tidak dihapus atau ditulis ulang. Data localStorage/IndexedDB versi lama tetap disimpan sebagai cadangan pemulihan; migrasi memiliki checkpoint dan aman diulang setelah kegagalan.

Upgrade Collections memasukkan favorit, isi playlist, dan download lama ke koleksi utama secara otomatis. Riwayat serta cache playback biasa tetap dapat berada di luar Collections.

Metadata musik yang dapat diedit hanya judul, artist dan album; judul sumber tetap tersimpan terpisah dan tidak dapat diedit. Album Artist, Genre, Year, Track Number dan Disc Number tidak lagi disimpan. Upgrade membersihkan field lama dari katalog secara otomatis, tetap mempertahankan koleksi, relasi, audio dan Undo. Impor backup lama tetap didukung.

## Pengujian

```powershell
npx playwright install chromium
npm run test:all
```

Suite tersebut mencakup build tools, Svelte/TypeScript, Vitest, Playwright dan Rust deterministik. Jika `tauri dev` sedang berjalan di Windows, gunakan target terpisah untuk menghindari executable yang terkunci:

```powershell
$env:CARGO_BUILD_TARGET = 'x86_64-pc-windows-msvc'
npm run test:all
```

`npm run check`, `npm run build` dan server tes Playwright menggunakan snapshot frontend terpisah di `.svelte-kit/verification/`, termasuk generated files dan cache Vite sendiri. Playwright memakai port 1422 dan tidak memakai ulang server dev pada port 1420. Ini mencegah pemeriksaan/build memicu reload pada aplikasi dev yang sedang berjalan. Workspace dibersihkan setelah selesai; sisa proses yang dihentikan paksa dibersihkan pada pemeriksaan berikutnya. Hasil build sukses tetap dipublikasikan ke `build/` untuk Tauri.

| Perintah                                                                                                        | Tujuan                                                                               |
| --------------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------ |
| `npm test`                                                                                                      | Unit, komponen dan kontrak IPC frontend                                              |
| `npm run test:integration`                                                                                      | Aplikasi Svelte dengan fixture IPC dan audio browser nyata                           |
| `npm run test:rust`                                                                                             | SQLite, filesystem, cache, proxy, migrasi dan subprocess deterministik               |
| `npm run test:live`                                                                                             | Search/stream, cache CDN, download immutable/cover dan reuse offline; perlu internet |
| `cargo test --locked --manifest-path src-tauri/Cargo.toml --test bundled -- --ignored`                          | Bridge NewPipe dan JRE bawaan pada path Windows, tanpa internet                      |
| `cargo fmt --manifest-path src-tauri/Cargo.toml --check`                                                        | Format Rust                                                                          |
| `cargo clippy --locked --manifest-path src-tauri/Cargo.toml --all-targets --features test-tools -- -D warnings` | Pemeriksaan native                                                                   |

Tes live memerlukan `npm run tools:prepare`; `RESONANCE_LIVE_QUERY` dan `RESONANCE_LIVE_VIDEO` dapat mengganti fixture. Tes Java mencegah regresi ClassNotFoundException pada canonical Windows path dan folder dengan spasi. Tes browser menggunakan fixture IPC; interaksi window manager, tray dan instalasi tetap memerlukan validasi manual.

## Build

```powershell
npm run tauri build -- --bundles nsis
```

Untuk debug installer: `npm run tauri build -- --debug --bundles nsis --target x86_64-pc-windows-msvc`. Output ada di `src-tauri/target/x86_64-pc-windows-msvc/debug/bundle/nsis/`. Installer harus menyertakan resource online; executable aplikasi saja tidak cukup. Bundling saat ini ditujukan untuk Windows x64.

Benchmark Windows terpasang menggunakan build khusus `test-tools`, profil SQLite/WebView2 temporer dan IPC native nyata. Skrip menolak executable produksi yang tidak memiliki isolasi profil; seluruh proses turunan WebView2 ikut diukur. Hasil lima sampel dan batas cakupan ada pada [spesifikasi](docs/PROJECT_SPEC.md#5-benchmark-dan-pengujian-ketahanan).

```powershell
$validationConfig = Join-Path (Get-Location) '.svelte-kit/windows-validation.json'
New-Item -ItemType Directory -Force (Split-Path $validationConfig) | Out-Null
@{ productName = 'Resonance Validation'; identifier = 'com.virya.resonance-validation' } |
  ConvertTo-Json | Set-Content -LiteralPath $validationConfig -Encoding ascii
npm run tauri build -- --features test-tools --target x86_64-pc-windows-msvc --bundles nsis --config $validationConfig
cargo build --locked --manifest-path src-tauri/Cargo.toml --features test-tools --target x86_64-pc-windows-msvc --release --bin resonance-benchmark-fixture
# Pasang installer hasil build ke lokasi pengujian, lalu berikan path executable itu:
node tools/windows/installed-online-smoke.mjs 'C:\path-to-test-install\tauri-app.exe'
node tools/windows/native-benchmark.mjs 'C:\path-to-test-install\tauri-app.exe'
node tools/windows/native-soak.mjs 'C:\path-to-test-install\tauri-app.exe'
$env:RESONANCE_SOAK_MODE = 'memory'
$env:RESONANCE_REPORT = Join-Path (Get-Location) '.svelte-kit/native-soak-detached.json'
node tools/windows/native-soak.mjs 'C:\path-to-test-install\tauri-app.exe'
Remove-Item Env:RESONANCE_SOAK_MODE, Env:RESONANCE_REPORT
$env:RESONANCE_BENCHMARK = '1'
npx playwright test tests/browser/performance.spec.ts tests/browser/performance-downloads.spec.ts tests/browser/performance-playback-session.spec.ts --workers=1
Remove-Item Env:RESONANCE_BENCHMARK
```

Smoke test online memakai satu klip YouTube untuk memeriksa Explore, playback, download, dan playback offline setelah restart. Soak default berjalan 120 menit dan memakai tiga audio WAV immutable melalui server HTTP native, navigasi halaman, serta sinyal offline/online terkontrol. Mode default menguji pemulihan setelah proses dihentikan paksa. Mode `memory` mempertahankan satu proses aplikasi, melepas koneksi CDP selama pengukuran, dan mencatat private working set serta private commit Tauri dan seluruh proses WebView2 dari Windows. `RESONANCE_SOAK_MINUTES` mengatur durasi, `RESONANCE_SOAK_SAMPLE_SECONDS` mengatur interval mode `memory`, dan `RESONANCE_SOAK_FIXTURE` memilih executable fixture dari target build khusus. Pengujian koneksi OS, sleep, dan perpindahan perangkat audio memerlukan pengujian Windows tersendiri. Benchmark menulis laporan ke `.svelte-kit/`.

Backup katalog otomatis: setiap 24 jam selama aplikasi berjalan (7 salinan), sebelum restore (3), sebelum update (3), dan snapshot database sebelum migrasi (3). Settings menyediakan pilihan backup portable dan pratinjau sebelum konfirmasi restore. Lokasi: `music-library/data/backups` dalam app data; tidak menyertakan audio. Ekspor manual untuk salinan di tempat lain. Snapshot `.sqlite` pra-migrasi untuk pemulihan administratif ketika aplikasi ditutup, bukan impor JSON.

Pembaruan aplikasi dan extractor disiapkan melalui signed updater Tauri. Settings menyediakan pemeriksaan update, pratinjau, pemasangan dan rollback eksplisit. Pemeriksaan otomatis sekali sehari; pemasangan selalu dikonfirmasi. Build pengembangan tidak memiliki kunci rilis, sehingga kanal ini belum aktif. Kunci privat tidak disimpan di repo atau aplikasi.

Untuk maintainer: buat pasangan kunci dengan `npx tauri signer generate` dan simpan kunci privat di secret release. Set `RESONANCE_UPDATE_PUBLIC_KEY` ke isi file public key, jalankan `node tools/releases/channel.mjs config 0.2.0 .svelte-kit/release-config.json`, lalu `npx tauri build --config .svelte-kit/release-config.json` dengan `TAURI_SIGNING_PRIVATE_KEY` dan password melalui environment. Build menyertakan extractor yang dipin dan menghasilkan installer NSIS beserta `.sig` dengan versi terikat tanda tangan. Buat `latest.json` melalui `node tools/releases/channel.mjs manifest 0.2.0 PATH_TO_SETUP.exe https://github.com/acvirya/resonance/releases/download/v0.2.0/ OUTPUT/latest.json`. Jalur argumen yang mengandung spasi harus dikutip. Verifikasi paket pada VM sebelum memublikasikan installer, `.sig`, dan manifest sebagai aset GitHub Release. Sertakan manifest rilis sebelumnya tanpa perubahan sebagai `previous.json` pada rilis terbaru agar Check rollback tersedia. Release helper hanya menyiapkan file; tidak mengunggah atau menerbitkan rilis.

Updater mewajibkan HTTPS dan signature yang mengikat versi. Paket rusak, tanpa tanda tangan, atau versi manifest yang diubah ditolak sebelum installer berjalan. Backup katalog harus berhasil sebelum pemasangan. Rollback mengganti aplikasi beserta extractor; tidak otomatis menurunkan schema katalog. Jika versi lama tidak kompatibel, pulihkan backup yang sesuai ketika aplikasi ditutup. Pemulihan installer yang gagal tetap dapat dilakukan dengan installer versi sebelumnya. Memutar kunci kepercayaan memerlukan rilis transisi yang masih ditandatangani kunci lama.

Versi build saat ini 0.1.1; versi frontend, native dan installer disinkronkan untuk pengujian upgrade dari 0.1.0.
