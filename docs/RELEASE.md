# Menyiapkan rilis Resonance

Rilis awal menargetkan installer NSIS Windows x64 dan APK beta Android ARM64. Gunakan profil dan akun uji terpisah. Catat versi, commit, hash artefak, perangkat, dan hasil pengujian untuk setiap kandidat.

## Build dan tanda tangan

1. Samakan versi di `package.json`, `package-lock.json`, `src-tauri/Cargo.toml`, `src-tauri/Cargo.lock`, dan `src-tauri/tauri.conf.json`. Gunakan tag berawalan `v` dengan versi tersebut. Jika APK disertakan, gunakan `versionCode` yang lebih tinggi dari setiap APK yang sudah dibagikan melalui jalur pemasangan yang sama.
2. Konfigurasikan GitHub Environment `release-staging-signing` untuk tag prerelease dan `release-signing` untuk tag stabil. Jalankan **Prepare Resonance release** dengan tag yang akan dibangun. Kosongkan `android_version_code` untuk rilis Windows saja. Workflow menyiapkan artefak. Opsi `create_draft` juga membuat draf GitHub Release setelah build berhasil.
3. Cocokkan SHA-256 paket yang diuji dengan `SHA256SUMS.txt`. Pastikan draf berisi installer Windows, `.sig`, `latest.json`, APK bila dipilih, kode sumber untuk tag yang sama, dan pemberitahuan lisensi dependensi. Untuk rilis stabil lanjutan, `previous.json` harus berisi manifest rilis stabil sebelumnya yang memang masih tersedia. Rilis pertama belum memiliki target rollback melalui updater.

| Pengaturan | Lokasi | Kegunaan |
| --- | --- | --- |
| `RESONANCE_UPDATE_PUBLIC_KEY` | Environment variable GitHub | Isi lengkap public key Tauri yang dimasukkan ke installer Windows. |
| `TAURI_SIGNING_PRIVATE_KEY`, `TAURI_SIGNING_PRIVATE_KEY_PASSWORD` | Environment secret GitHub | Menandatangani paket updater dengan pasangan public key yang sesuai. |
| `RESONANCE_UPDATE_ENDPOINT` | Environment variable GitHub untuk prerelease | URL HTTPS khusus staging yang berakhir dengan `/latest.json`. Gunakan key staging yang terpisah dari key stabil. |
| `RESONANCE_WINDOWS_PFX_BASE64`, `RESONANCE_WINDOWS_PFX_PASSWORD` | Environment secret GitHub opsional | Jalur Authenticode bila sertifikat tersedia sebagai PFX. Verifikasi status `Valid` pada installer publik. |
| `RESONANCE_ANDROID_KEYSTORE_BASE64`, `RESONANCE_ANDROID_STORE_PASSWORD`, `RESONANCE_ANDROID_KEY_ALIAS`, `RESONANCE_ANDROID_KEY_PASSWORD` | Environment secret GitHub jika membangun APK | Menandatangani APK beta. Simpan cadangan keystore dan pertahankan identitas tanda tangan untuk upgrade. |
| `RESONANCE_GOOGLE_OAUTH_CLIENT_ID`, `RESONANCE_GOOGLE_OAUTH_CLIENT_SECRET` | Environment variable GitHub dan environment secret GitHub | Membundel identitas OAuth desktop rilis ketika Drive Sync disertakan. |

Simpan kunci privat di penyimpanan kredensial. Tanda tangan Tauri melindungi paket yang diterima updater. Windows memakai Authenticode untuk memeriksa identitas penerbit. Jika sertifikat berada di perangkat keras atau layanan penandatanganan, siapkan jalur Authenticode itu pada build sebelum membuat signature updater. [Tauri updater](https://v2.tauri.app/plugin/updater/) · [Android app signing](https://developer.android.com/studio/publish/app-signing)

### Menyiapkan identitas rilis pertama

1. Buat pasangan kunci updater dengan `npm run tauri -- signer generate --write-keys <path-di-luar-repo>`. Simpan kunci privat dan kata sandinya di penyimpanan kredensial, lalu isi secret GitHub dan public key pada environment yang sesuai. Simpan cadangan kunci privat sebelum membagikan installer pertama karena versi yang sudah dipasang menggunakan public key tersebut untuk memeriksa update. [Tauri updater](https://v2.tauri.app/plugin/updater/) · [GitHub deployment environments](https://docs.github.com/en/actions/concepts/workflows-and-actions/deployment-environments)
2. Untuk APK beta yang dibagikan langsung, buat keystore di luar repositori dengan `keytool -genkeypair -keystore <path-keystore> -storetype PKCS12 -alias resonance -keyalg RSA -keysize 2048 -validity 10000`. Gunakan prompt `keytool` untuk kata sandi. Simpan cadangan keystore dan isi secret Android di GitHub. Catat SHA‑1 sertifikat dari `apksigner verify --print-certs <apk>` setelah build. Jika kelak distribusi pindah ke Play App Signing, catat sertifikat yang menandatangani APK terpasang dari Play Console. [Android app signing](https://developer.android.com/studio/publish/app-signing)
3. Buat atau pilih proyek Google Cloud rilis. Aktifkan Drive API, konfigurasikan layar izin, dan buat dua OAuth client pada proyek yang sama. Masukkan client Desktop pada environment rilis. Untuk client Android, masukkan `com.virya.tauri_app` dan SHA‑1 dari sertifikat APK yang benar. Uji dengan satu akun uji pada Windows dan Android sebelum membuka akses kepada pengguna. [Penyiapan OAuth dan uji dua perangkat](CATALOGUE_SYNC_PLAN.md#penyiapan-oauth-untuk-uji)
4. Pilih sertifikat atau layanan Authenticode Windows. Workflow saat ini mendukung PFX. Bila penyedia menyimpan kunci pada perangkat keras atau di layanan penandatanganan, hubungkan penyedia ke proses build dan verifikasi tanda tangan sebelum mengunggah installer. [Opsi penandatanganan Windows](https://learn.microsoft.com/windows/apps/package-and-deploy/code-signing-options)

Untuk staging, letakkan `latest.json`, installer dan `.sig` dari workflow dalam direktori HTTPS yang ditunjuk oleh `RESONANCE_UPDATE_ENDPOINT`. Workflow mengisi URL installer dari direktori tersebut. Untuk menyiapkan kanal staging secara lokal, gunakan `node tools/releases/channel.mjs manifest VERSION INSTALLER --staging-feed OUTPUT` dengan variabel yang sama. Periksa `latest.json` dan `previous.json` pada layanan yang akan dipakai oleh aplikasi sebelum memindahkan pengguna ke kanal stabil.

### Memilih penandatangan Windows

Jika belum punya sertifikat Authenticode, periksa kelayakan opsi berikut sebelum menyiapkan integrasi build.

- **Certum Open Source Code Signing** adalah layanan berbayar untuk distribusi open-source nonkomersial. Certum memverifikasi identitas penerbit dan proyek. Konfirmasikan dukungan untuk negara penerbit dan komponen yang disertakan di installer sebelum membeli. [Produk Certum](https://shop.certum.eu/open-source-code-signing-on-simplysign.html?___store=certum_en) · [Dokumen verifikasi Certum](https://support.certum.eu/en/code-signing-required-documents/)
- **SignPath Foundation** menawarkan penandatanganan gratis dengan syarat proyek sudah dirilis dalam bentuk yang akan ditandatangani dan komponennya memenuhi persyaratan open-source program. Periksa kelayakan setiap komponen, termasuk bobot model jika disertakan pada paket yang diajukan. [Syarat SignPath Foundation](https://signpath.org/terms)
- **Microsoft Artifact Signing Public Trust** menerima pengembang individu yang berlokasi di Amerika Serikat atau Kanada. Opsi organisasi mencakup lebih banyak negara. Cocokkan identitas penerbit dengan wilayah yang didukung. [Persyaratan Artifact Signing](https://learn.microsoft.com/en-us/azure/artifact-signing/quickstart)

Penerbit menyelesaikan verifikasi identitas langsung dengan penyedia. Jika penyedia membutuhkan perintah penandatanganan khusus, integrasikan lewat `bundle.windows.signCommand` di Tauri. Uji `Get-AuthenticodeSignature` pada installer final dan pastikan statusnya `Valid`. Buat dan uji signature updater dari byte installer yang sudah ditandatangani. [Penandatanganan Windows di Tauri](https://v2.tauri.app/distribute/sign/windows/)

### Uji updater melalui HTTPS lokal

Di Windows dengan OpenSSL dan toolchain build terpasang, jalankan `node tools/releases/windows-updater-fixture.mjs`. Jalankan perintah smoke test yang dicetak setelah kedua installer selesai dibuat. HTTPS berjalan di `127.0.0.1:9412` dengan CA sementara khusus paket uji. Kedua installer memakai identitas aplikasi dan katalog terpisah. Uji ini memeriksa upgrade, backup sebelum update, rollback, serta penolakan paket rusak dan versi manifest yang berbeda dari versi pada tanda tangan.

## Uji paket terpasang

| Area | Skenario dan syarat lulus |
| --- | --- |
| Windows | Pasang di profil Windows terpisah. Pastikan pembukaan pertama, pencarian, playback dari perangkat dan jaringan, Downloads, serta restart bekerja. Tutup ke tray, buka kembali, uji media keys, ganti output audio, serta sleep dan resume. Catat siklus playback panjang dan memori seluruh proses WebView2. |
| Updater | Dengan dua paket staging dan satu key, coba upgrade dari versi terpasang, verifikasi backup dan data setelah restart, lalu uji rollback. Sajikan paket rusak atau versi manifest yang salah dan pastikan instalasi ditolak. Jika database kandidat sudah bermigrasi, uji pemulihan snapshot format lama saat proses aplikasi tertutup. |
| Android | Verifikasi APK aktual dengan `apksigner verify --print-certs`. Pasang pada ARM64 yang dituju. Uji pencarian, unduhan, playback offline, layar terkunci, notifikasi dan tombol media, perpindahan jaringan, restart, serta upgrade dengan sertifikat yang sama. Uji navigasi Back saat drawer terbuka. Ekspor lalu impor katalog melalui folder Downloads di pemilih berkas Android dan cocokkan isi cadangan. Periksa APK menyertakan lisensi. |
| Penyimpanan | Jalankan integrasi native untuk ENOSPC, penghentian paksa saat download/impor/Undo, dan pemulihan berikutnya. Jalankan uji aplikasi di profil uji. Hindari mengisi disk host dan gunakan kegagalan yang disimulasikan. Uji impor ke katalog besar dan bandingkan ID katalog serta urutan playlist setelah restore. |
| Google Drive | Gunakan client Desktop dan Android pada proyek yang sama dan aktifkan Drive API. Daftarkan package dan SHA-1 sertifikat APK yang benar. Bila distribusi lewat Play App Signing, gunakan sertifikat app signing yang menandatangani APK perangkat. Uji penggabungan awal, dua perubahan serentak saat salah satu perangkat offline, reconnect setelah token dicabut, dan perbandingan status **Same catalogue**. Verifikasi bahwa perubahan lokal tetap ada setelah akses dicabut. |

Cadangkan katalog lewat **Settings → General → Export catalogue**. Pemulihan portabel memakai **Import catalogue**, lalu pratinjau **Restore catalogue**. Paket updater mengganti executable dan extractor. Untuk memakai kembali database pra-migrasi, tutup aplikasi dan pulihkan snapshot yang cocok dari `music-library/data/backups`. Simpan salinan profil saat ini sebelum mengganti database. Catat hasil media keys, sleep, dan pemulihan setelah OS restart secara terpisah dari tes browser. [Panduan pengembangan](DEVELOPMENT.md) · [Uji Android](ANDROID_PILOT.md) · [Rancangan dan hasil uji Sync](CATALOGUE_SYNC_PLAN.md)

## Hasil uji kandidat lokal

Kandidat `0.1.2-rc.1` dibangun dan diuji pada 20 Desember 2026 dengan profil terpisah dan kunci penandatanganan khusus pengujian. Versi kandidat berasal dari konfigurasi build lokal. Artefak dan `SHA256SUMS.txt` tersedia di `.svelte-kit/release-candidate/`. Gunakan artefak ini untuk pengujian lokal. [Uji Android sebelumnya](ANDROID_PILOT.md)

| Area | Hasil |
| --- | --- |
| Windows x64 (NSIS) | Pemasangan dan startup di profil terpisah lulus. Ketiga alat bawaan terdeteksi. Pencarian YouTube, pemutaran WebView2 dengan cache dimatikan, download, serta pemulihan queue dan pemutaran file unduhan setelah restart lulus. Kondisi offline disimulasikan di WebView2. Uji IPC untuk ekspor, pratinjau, Undo, restore, dan backup otomatis juga lulus. Jendela dapat ditutup ke tray dan dibuka kembali. Tombol fisik Play/Pause diterima saat jendela tersembunyi. Posisi playback terus maju setelah output audio Windows diganti. |
| Updater Windows x64 | Kanal HTTPS lokal memasang upgrade dari `0.1.2-rc.1` ke `0.1.2-rc.2`, membuat backup katalog, lalu mengembalikan `0.1.2-rc.1`. Favorit dan playlist bertahan di kedua arah. Paket dengan satu byte berubah dan manifest yang mengumumkan versi berbeda ditolak. Kedua installer memakai kunci pengujian. |
| Android ARM64 | APK rilis dengan identitas uji dipasang pada Galaxy A35 dengan Android 16. Pencarian, startup playback untuk trek berdurasi 29 menit, daftar Radio, dan navigasi Back yang menutup Queue Drawer lulus. Notifikasi kontrol media serta aksi Play/Pause bekerja di latar belakang. Dalam keadaan layar mati, akhir trek pertama memicu playback trek unduhan berikutnya. Unduhan dapat diputar setelah aplikasi dihentikan paksa dan dibuka lagi dalam mode pesawat dengan Wi-Fi mati. Playback dari unduhan juga terus berjalan saat Wi-Fi terputus dan tersambung kembali dengan data seluler mati. Upgrade `0.1.2-rc.1` ke `0.1.2-rc.2` dengan sertifikat yang sama mempertahankan favorit. APK dengan ID distribusi lulus verifikasi tanda tangan uji, penyertaan lisensi, serta alignment ZIP dan ELF 16 KB. |
| Picker dokumen Android | APK `0.1.2-rc.3` mengimpor cadangan dari Downloads lewat pemilih berkas sistem, menampilkan pratinjau, lalu memulihkan katalog. Hasil ekspor dari pemilih yang sama cocok dengan masukan untuk kedua trek, satu favorit, edit metadata, dan urutan satu playlist. Ekspor diagnostik menghasilkan JSON yang dapat dibaca. Cadangan listening history dan track characteristics lulus pemeriksaan integritas SQLite. |
| Pemeriksaan otomatis | Svelte check lulus tanpa peringatan. Tes tool 18 lulus, unit frontend 348 lulus, browser 252 lulus dan 3 dilewati, serta Rust 247 lulus dan 10 diabaikan. Tes Android mencakup tiga tes generator aturan jaringan dan tiga tes picker dokumen. Uji kegagalan penyimpanan menggunakan injeksi ENOSPC. |

Build rilis Android kini menyertakan aturan akses loopback untuk audio lokal bersama daftar domain pemeriksaan pencabutan sertifikat dari verifier TLS. Sampel streaming yang sebelumnya gagal dapat diputar setelah perbaikan. Sampel lain masih mengembalikan kesalahan ekstraksi atau HTTP 403. Status jeda retry dan pembatalan download terverifikasi pada perangkat. [Catatan rilis rustls-platform-verifier](https://github.com/rustls/rustls-platform-verifier/releases)

Windows masih memerlukan Authenticode produksi, pengujian kanal staging yang di-host, sleep dan resume, serta hasil sesi panjang pada kandidat ini. Pengujian koneksi Android memakai playback unduhan. Perpindahan Wi-Fi ke data seluler saat streaming masih perlu diuji. Untuk Drive Sync rilis, gunakan OAuth Desktop dan Android yang sesuai dengan paket bertanda tangan produksi dan ulangi pengujian dua perangkat.

## Pemeriksaan sebelum publikasi

- Tinjau jalur distribusi dan fungsi streaming serta download YouTube terhadap ketentuan layanan yang berlaku. Tentukan fungsi dan izin yang mendukung jalur rilis yang dipilih. [YouTube Terms of Service](https://www.youtube.com/t/terms)
- Sertakan salinan GPLv3, kode sumber yang sesuai dengan build, skrip build, dan pemberitahuan dependensi. Cocokkan sumber dan kewajiban distribusi dari executable bawaan dengan lockfile, terutama build FFmpeg dan dependensi yang ditautkan. Periksa lisensi bobot rekomendasi dan sertakan atribusi masing-masing. [Lisensi kode](../LICENSE) · [Komponen bawaan](../tools/online/THIRD_PARTY.md)
- Pastikan layar izin Google OAuth, identitas aplikasi, dan kebijakan privasi menggunakan konfigurasi distribusi. Periksa status **Testing** atau **In production** dan persyaratan verifikasi pada proyek Google OAuth yang dipilih. [Google OAuth consent](https://developers.google.com/workspace/guides/configure-oauth-consent) · [Drive API scopes](https://developers.google.com/workspace/drive/api/guides/api-specific-auth) · [Privasi Resonance](../PRIVACY.md)
- Isi catatan rilis di `docs/releases/<tag>.md` dengan perubahan pengguna, batasan beta atau migrasi, cara backup, dan jalur pelaporan masalah. Workflow menggunakan berkas tersebut bila tersedia. Publikasikan draf setelah paket yang sama menyelesaikan pemeriksaan yang berlaku.
