# Pengembangan Resonance

Panduan ini mencakup menjalankan aplikasi dari kode sumber, pengujian, pembuatan installer, dan persiapan rilis. Untuk detail implementasi, lihat [arsitektur](ARCHITECTURE.md) dan [spesifikasi proyek](PROJECT_SPEC.md).

Penyiapan OAuth untuk uji Google Drive dan desain fitur sinkronisasi ada di [rencana sinkronisasi katalog](CATALOGUE_SYNC_PLAN.md).

## Menjalankan di Windows

Windows x64 membundel yt-dlp/EJS, Deno, FFmpeg/ffprobe, NewPipeExtractor dan Java runtime. Pengguna tidak perlu memasang tool, mengatur PATH, atau memilih provider. Resolusi stream mencoba provider yang terakhir berhasil untuk operasi tersebut, lalu alternatifnya jika sumber gagal. Android membundel NewPipe dan yt-dlp melalui youtubedl-android 0.18.1. Metadata diambil dari YouTube Music berdasarkan ID video yang sama.

Untuk menguji bridge Android, pasang APK debug dan APK instrumentasi dari target `assembleUniversalDebugAndroidTest`. Tes versi berjalan tanpa jaringan. Tambahkan `-e live true` untuk menguji pencarian metadata langsung.

```powershell
adb shell am instrument -w -e class com.virya.tauri_app.AndroidYtDlpTest com.virya.tauri_app.debug.test/androidx.test.runner.AndroidJUnitRunner
```

Prasyarat pengembangan: Node.js 24, npm, Rust stable, JDK 17+ untuk mengompilasi bridge, serta [prasyarat Tauri Windows](https://v2.tauri.app/start/prerequisites/) termasuk MSVC Build Tools, Windows SDK dan WebView2.

```powershell
git clone https://github.com/acvirya/resonance.git
cd resonance
npm ci
npm run tauri dev
```

Sebelum membuat tag, jalankan `npm run tools:check-releases`. Workflow rilis memeriksa versi stabil yt-dlp, NewPipeExtractor, Deno, youtubedl-android, BgUtils dan WPC sebelum build Windows dan Android. Jika ada versi baru, perbarui pin, checksum SHA-256 dan notices, lalu uji ulang sebelum membuat tag. Windows dan Android memakai satu versi yt-dlp dari `tools/online/artifacts.lock.json`. Android mengganti skrip bawaan AAR dengan zipapp dari rilis tersebut.

Hook Tauri menjalankan `npm run tools:prepare`: mengunduh versi terkunci, memverifikasi SHA-256, mengompilasi bridge dan menyiapkan resource. Build berikutnya memakai cache. Tidak ada download dependensi saat startup aplikasi. Notices dan source bridge terdapat pada [THIRD_PARTY.md](../tools/online/THIRD_PARTY.md) dan paket aplikasi.

`npm run dev` menyediakan preview frontend; penyimpanan, desktop dan integrasi YouTube memerlukan runtime Tauri.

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

Benchmark Windows terpasang menggunakan build khusus `test-tools`, profil SQLite/WebView2 temporer dan IPC native nyata. Skrip menolak executable produksi yang tidak memiliki isolasi profil; seluruh proses turunan WebView2 ikut diukur. Hasil lima sampel dan batas cakupan ada pada [spesifikasi](PROJECT_SPEC.md#5-benchmark-dan-pengujian-ketahanan).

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

Gunakan profil Windows terpisah untuk menguji installer. Workflow bertag menyiapkan installer, signature, manifest updater dan draf GitHub Release bila dipilih. Petunjuk kunci, staging, dan pengujian paket ada di [panduan rilis](RELEASE.md).

Updater mewajibkan HTTPS dan signature yang mengikat versi. Paket rusak, tanpa tanda tangan, atau versi manifest yang diubah ditolak sebelum installer berjalan. Backup katalog harus berhasil sebelum pemasangan. Rollback mengganti aplikasi beserta extractor; tidak otomatis menurunkan schema katalog. Jika versi lama tidak kompatibel, pulihkan backup yang sesuai ketika aplikasi ditutup. Pemulihan installer yang gagal tetap dapat dilakukan dengan installer versi sebelumnya. Memutar kunci kepercayaan memerlukan rilis transisi yang masih ditandatangani kunci lama.

Sinkronkan versi frontend, native dan installer saat menyiapkan rilis.
