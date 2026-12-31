# Rencana sinkronisasi katalog

Catalogue Sync tersedia lewat **Settings → Storage & Sync**. Penggabungan dan sinkronisasi dua arah melalui Google Drive `appDataFolder` sudah diuji antara profil Windows terisolasi dan APK debug pada Galaxy A35. Untuk kredensial distribusi dan uji akun publik, gunakan [panduan publikasi Google Drive Sync](RELEASE.md#publikasi-google-drive-sync).

## Cakupan pertama

Sinkronisasi Windows dan Android mencakup Collections, Favorites, playlist beserta urutan dan keanggotaannya, serta metadata katalog termasuk sumber, edit manual, dan data bawaan untuk reset. SQLite lokal tetap melayani pembacaan dan penulisan aplikasi saat offline. Google Drive menyediakan penyimpanan bersama agar perangkat bisa bertukar perubahan pada waktu berbeda tanpa server Resonance.

Audio offline, cache, histori dan antrean download, sesi playback, preferensi perangkat, kredensial, dan karakteristik hasil ekstraksi tetap lokal. Jika penghapusan dari Collections diterapkan di perangkat lain, gunakan aturan Catalogue yang sama untuk favorit, playlist, dan pembersihan audio lokal. Penghapusan download saja berlaku di perangkat itu.

## Riwayat interaksi antarperangkat

Event biasa tetap memakai batch `resonance-events-v2-`. Undo keanggotaan koleksi, favorit, dan playlist yang membawa `undoOfActionId` memakai batch `resonance-events-v3-`. Klien lama mengabaikan batch ini. Perbarui kedua perangkat untuk menyamakan riwayat pembatalan dan sinyal rekomendasi. Saat sinkronisasi pertama setelah pembaruan, cursor terpisah per akun memeriksa Undo yang masih tersedia dalam retensi 90 hari, termasuk yang dilewati pengunggah lama. Pembacaan berulang atau penerimaan Undo sebelum aksi asal tetap menghasilkan sinyal yang sama.

Drive menyimpan batch event terpisah dari katalog. UUID riwayat perangkat dan nomor urut asal menunjukkan urutan lokal. ID event mencegah penghitungan ganda ketika perangkat membaca ulang batch. Sejak beta.6, setiap perangkat menerbitkan statistiknya sendiri dalam snapshot terkompresi dengan UUID riwayat, revisi monoton dan checksum. Snapshot baru menggantikan kontribusi perangkat tersebut secara atomik. Statistik gabungan menjumlahkan hitungan dan durasi serta mengambil waktu putar terakhir terbesar. Hari laporan memakai UTC. Statistik harian dipertahankan 18 bulan dan total per trek tetap tersedia setelah event mentah kedaluwarsa. Event impor hanya mendukung log dan sinyal terbaru. Migrasi v6 ke v7 mereset riwayat lama satu kali. Batch v1 hanya diperiksa untuk kedaluwarsa. Persamaan revisi katalog hanya berlaku untuk katalog.

Perangkat mengabaikan event yang sudah berusia 90 hari saat impor. Retensi lokal memeriksa agregasi sebelum menghapus data mentah. Sinkronisasi berikutnya menghapus batch di Drive setelah event terbaru di dalamnya mencapai 90 hari. Perangkat yang lama offline dapat melewatkan event yang sudah kedaluwarsa.

## Penyiapan OAuth untuk uji

Gunakan satu proyek pengembangan untuk kedua client. Proyek rilis punya proyek Google Cloud dan client tersendiri. Selama uji, pakai akun Google yang sama di kedua perangkat, dengan katalog uji atau berkas probe sederhana. [Kebijakan proyek dan client OAuth](https://developers.google.com/identity/protocols/oauth2/policies)

1. Buat proyek **Resonance Sync Dev** di [Google Cloud Console](https://console.cloud.google.com/projectcreate). Pilih proyek itu, lalu aktifkan [Google Drive API](https://console.cloud.google.com/apis/library/drive.googleapis.com).
2. Buka **Google Auth Platform → Branding**. Isi nama **Resonance Sync Dev**, email dukungan, dan email kontak. Untuk akun Gmail pribadi dan pengujian lintas akun, pilih **External** dengan status **Testing**. Di **Audience → Test users**, tambahkan akun yang akan dipakai. Otorisasi untuk scope Drive dalam mode Testing kedaluwarsa setelah tujuh hari. [Konfigurasi consent](https://developers.google.com/workspace/guides/configure-oauth-consent) · [Status Testing](https://support.google.com/cloud/answer/15549945)
3. Di **Data Access → Add or remove scopes**, tambahkan `https://www.googleapis.com/auth/drive.appdata`. Scope ini hanya memberi akses ke berkas milik Resonance di `appDataFolder`. [Scope Drive](https://developers.google.com/workspace/drive/api/guides/api-specific-auth) · [Folder data aplikasi](https://developers.google.com/workspace/drive/api/guides/appdata)
4. Di **Clients → Create client**, pilih **Desktop app** dan beri nama **Resonance Windows Dev**. Unduh JSON saat kredensial dibuat. Simpan sebagai `%LOCALAPPDATA%\Resonance\oauth-pilot\desktop-client.json`, di luar repositori. Windows memakai browser sistem, callback loopback `127.0.0.1` dengan port sementara, validasi `state`, dan OAuth PKCE. [OAuth aplikasi desktop](https://developers.google.com/identity/protocols/oauth2/native-app)
5. Buat client **Android** bernama **Resonance Android Debug**. Gunakan package `com.virya.tauri_app.debug` dan SHA-1 sertifikat APK debug yang dipasang. `AuthorizationClient` menggunakan identitas aplikasi Android untuk meminta izin Drive melalui Google Play Services. Build rilis memakai package `com.virya.tauri_app` dan SHA-1 sertifikat penandatangan build yang didistribusikan. [Otorisasi Android](https://developer.android.com/identity/authorization) · [Scope Drive pada Play Services](https://developers.google.com/android/reference/com/google/android/gms/common/Scopes)

Untuk mengulang verifikasi identitas Android, jalankan `apksigner verify --print-certs PATH_TO_APK` dari Android SDK Build Tools terhadap APK yang akan dipasang. Untuk build lokal, `./gradlew :app:signingReport` dari `src-tauri/gen/android` juga menampilkan sertifikat varian yang dikonfigurasi. Utamakan sertifikat APK aktual jika keduanya berbeda. [apksigner](https://developer.android.com/tools/apksigner)

Simpan client secret dan token di luar Git, log, serta pesan. Langkah cloud selesai ketika API aktif, scope dan penguji tercatat, dan kedua client ada dalam proyek yang sama. Pembuktian akses memerlukan consent akun pada masing-masing perangkat dan uji tulis-baca lintas platform.

Build desktop debug membaca konfigurasi pilot tadi. Build desktop juga menerima file `google-drive-client.json` di direktori konfigurasi aplikasi, lokasi eksplisit lewat `RESONANCE_GOOGLE_OAUTH_CLIENT`, atau `RESONANCE_GOOGLE_OAUTH_CLIENT_ID` dan `RESONANCE_GOOGLE_OAUTH_CLIENT_SECRET` dari lingkungan build. Desktop menyimpan refresh token di penyimpanan kredensial OS per profil. Android menggunakan client yang cocok dengan package dan tanda tangan APK, lalu meminta access token ke Google Play Services. Aplikasi memeriksa identitas akun Drive sebelum bertukar data. **Disconnect** mempertahankan perubahan lokal dan mengharuskan pengguna menghubungkan kembali akun yang sama.

## Menghubungkan perangkat

1. Di perangkat pertama, buka **Settings → Storage & Sync → Connect Google Drive**. Pilih akun Google dan izinkan akses folder data aplikasi.
2. Tinjau jumlah Collections, Favorites, playlist, dan edit manual di kedua sisi. Jumlah menunjukkan isi masing-masing sisi sebelum penggabungan. Tekan **Merge and enable sync** untuk menyimpan backup lokal dan memulai pertukaran.
3. Hubungkan perangkat kedua dengan akun yang sama. Setelah keduanya mengirim konfirmasi pada revisi yang sama, panel **Devices** menampilkan **Same catalogue**. Sinkronisasi otomatis berlangsung paling banyak satu kali per 24 jam per akun selama aplikasi aktif. Percobaan manual memulai ulang interval. **Sync now** menjalankan pertukaran segera.
4. Buka **Metadata conflicts** untuk memilih nilai ketika dua edit manual menyentuh field yang sama. Jika panel melaporkan masalah riwayat, **Recheck Drive history** memindai ulang folder tanpa menghapus katalog atau perubahan lokal.

**Remove device** memutus sinkronisasi perangkat tujuan satu kali, saat perangkat itu melakukan sinkronisasi berikutnya. Perangkat menyimpan katalog dan edit lokalnya. Untuk menyambung kembali, pengguna masuk dengan akun Google yang sama dan mengonfirmasi penggabungan. Perbarui kedua perangkat agar keduanya mengenali konfirmasi ini.

Setiap permintaan pemutusan memiliki ID tersendiri. Konfirmasi sambung ulang mencatat permintaan yang ada saat pratinjau. Perintah baru yang datang setelah pratinjau tetap berlaku. Perangkat lain membaca kedua jenis catatan dari Drive dan menampilkan kembali perangkat setelah semua permintaan untuknya sudah dikonfirmasi.

## Alur data

1. Trigger Catalogue mencatat entitas yang berubah di `sync_dirty` dalam transaksi domain yang sama. Worker membaca penanda itu, membuat nomor urut per instalasi dan batch `sync_outbox`, lalu menyimpan hasil dalam satu transaksi. Outbox berdiri sendiri dari Events History. Penerapan dari Drive tidak menghasilkan event interaksi atau upload balik.
2. Worker membungkus operasi dalam batch. Jika satu batch melampaui batas berkas 4 MiB, worker membelahnya pada batas entitas dan memberi nomor urut berurutan. Setiap operasi memiliki `device_id`, nomor urut, dan versi per perangkat yang sudah diamati saat perubahan dibuat. Upload ulang memakai identitas berkas Drive yang sama, lalu memverifikasi isi jika Drive melaporkan berkas sudah ada. [Drive upload dengan ID tetap](https://developers.google.com/workspace/drive/api/guides/create-file#use_a_pre-generated_id_to_upload_files)
3. Saat pertama bergabung, worker mengambil cursor perubahan sebelum membaca batch yang sudah tersimpan. Pembacaan awal mengambil hingga empat berkas Drive sekaligus dan memvalidasi serta menyimpannya secara berurutan. Pratinjau menampilkan status login, pemeriksaan akun, jumlah berkas yang diperiksa, dan persiapan ringkasan penggabungan. Perangkat yang sudah bergabung membaca Changes API sejak cursor terakhir setiap 45 detik selama aktif, saat aplikasi dibuka atau kembali aktif, saat jaringan tersambung, dan saat **Sync now** ditekan. Pada pembacaan bertahap, cursor maju setelah seluruh halaman tercatat di SQLite. Pada pemindaian penuh, cursor baru disimpan setelah backup yang diperlukan selesai, batch diterapkan, dan progres perangkat lain terverifikasi. [Google Drive Changes](https://developers.google.com/workspace/drive/api/guides/manage-changes)
4. Penerima memvalidasi versi protokol, identitas, ukuran, dan bentuk setiap field. Batch masuk ke `sync_inbox` sebelum penerapan. Penerapan perubahan, revisi per pengirim, dan penghapusan isi inbox yang diproses terjadi dalam transaksi yang sama. Dependensi yang belum tiba atau progres peer yang belum bisa dicapai memicu pemindaian penuh sebelum perangkat mengunggah perubahan. Jika pemindaian penuh masih menemukan celah, sync dijeda dan outbox tetap tersimpan. Operasi jaringan berada di luar transaksi SQLite.
5. Setiap perangkat menerbitkan progres yang telah diterapkannya untuk tiap pengirim. Pada revisi yang sama, perangkat membandingkan checksum dari register sinkronisasi yang diurutkan secara deterministik sebelum upload. Perbedaan checksum menjeda sync. File dari instalasi sendiri yang belum tercatat hanya diterima jika payload dan ID berkas cocok dengan upload yang menunggu konfirmasi. Pemeriksaan ini menjeda sinkronisasi saat snapshot lokal yang dipulihkan tertinggal dari riwayat instalasi tersebut di Drive. Panel menampilkan **Same catalogue** jika checksum dan progres cocok serta perangkat lokal tidak memiliki perubahan yang masih menunggu.

UI membedakan perubahan yang tersimpan lokal, sudah diunggah, dan sudah diterapkan oleh perangkat lain berdasarkan konfirmasi terakhir. Jika B sudah mengunggah `B:8` lalu offline, A dapat mengambil `B:8` dan menyamai versi B saat itu. Jika B masih punya mutasi yang belum sempat diunggah, A baru bisa melihatnya setelah upload berhasil.

Pembacaan Drive yang terputus atau timeout dicoba ulang sekali. Jika pratinjau masih gagal, tombol sambungkan kembali langsung dapat digunakan.

## Penggabungan dan pemulihan

| Kasus | Rancangan perilaku |
| --- | --- |
| Perubahan independen | Gabungkan per field dan per entri playlist. Pertahankan identitas YouTube dan UUID playlist. |
| Edit manual bersamaan pada field yang sama | Simpan kedua nilai, tampilkan satu nilai sementara secara konsisten di setiap perangkat, dan terbitkan pilihan pengguna sebagai operasi penyelesaian baru. |
| Edit otomatis dan manual | Pertahankan edit manual saat keduanya terjadi bersamaan. Reset dan penggantian metadata yang diminta eksplisit mengikuti aturan Catalogue dan versi field yang sudah dilihat pengguna. |
| Penghapusan bersamaan dengan edit | Penghapusan Collections atau playlist menang. Penanda penghapusan dan generasi keanggotaan membatasi klaim lama. Penambahan ulang eksplisit membuka keanggotaan baru. Saat keberadaan induk berubah, perangkat menghitung ulang anggota dari klaim yang token playlist dan treknya masih aktif. |
| Perubahan urutan bersamaan | Identifikasi entri playlist secara stabil dan gunakan aturan pengurutan deterministik, termasuk ketika entri yang sama dipindahkan di dua perangkat. |
| Undo setelah perubahan dari perangkat lain | Undo yang aman diterbitkan sebagai perubahan baru. Undo katalog yang dibuat sebelum penyambungan pertama dan yang menyentuh entitas yang telah diubah oleh perangkat lain ditahan agar salinan baru tidak tertimpa. |
| Dua katalog sudah terisi | Tampilkan preview dan gabungkan berdasarkan ID. Playlist bernama sama dengan UUID berbeda tetap ada. |
| Perubahan massal atau data Drive hilang | Simpan hingga tiga backup lokal `before-sync`. Riwayat yang sebelumnya terverifikasi dan kemudian hilang atau berubah menyebabkan sync dijeda. Katalog dan outbox lokal tetap tersimpan. |

Pertahankan batch pada rilis pertama. Pemangkasan memerlukan snapshot terverifikasi dengan progres dan penanda penghapusan, serta jalur bergabung ulang yang mempertahankan perubahan lokal perangkat lama. Reset katalog lintas perangkat perlu desain pergantian generasi dan konfirmasi eksplisit sebelum ditambahkan.

## Milestone dan verifikasi

- [x] Verifikasi package dan SHA-1 dari APK debug yang terpasang pada perangkat pilot.
- [x] Verifikasi bahwa ekspor client Desktop dan Android memakai ID berbeda dalam proyek Google Cloud yang sama. Ekspor Android tidak memuat package atau SHA-1. Konfigurasi tersebut diuji melalui persetujuan Android.
- [x] Uji consent di browser Windows, pertukaran kode OAuth, dan permintaan baca Drive `appDataFolder`.
- [x] Uji otorisasi native Android melalui `AuthorizationClient` di build debug Resonance dengan akun Google yang sama. Windows dan Android masing-masing membuat berkas sintetis di `appDataFolder`, lalu perangkat lain memverifikasi nama dan isi berkas. Kedua berkas dibersihkan setelah uji.
- [x] Uji inti Catalogue Sync dengan Drive tiruan untuk cursor bertahap, batch terbalik, konflik offline, perubahan playlist dan Favorites melalui API Catalogue, penghapusan riwayat, kegagalan penulisan, dan upload ulang ID yang sama setelah restart.
- [x] Tambahkan koneksi di Settings, preview penggabungan awal, progres per perangkat, pause, serta penyelesaian konflik. Uji kedua tata letak melalui IPC tiruan Playwright.
- [x] Buka **Settings → Sync** di aplikasi Windows WebView2 pada profil terisolasi dan periksa status melalui IPC asli. Build APK debug Android arm64 berhasil.
- [x] Pasang APK debug melalui ADB di Samsung Galaxy A35, buka **Settings → Sync**, dan verifikasi bahwa **Connect Google Drive** menampilkan pratinjau penggabungan dengan jumlah katalog lokal dan Drive. **Cancel** menutup pratinjau dan mengembalikan layar ke **Connect Google Drive**.
- [x] Jalankan penggabungan awal dari Galaxy A35 ke Drive yang kosong. Pratinjau baca ulang dari Drive merekonstruksi 4.742 trek, 118 favorit, 3 playlist, dan 3 edit metadata. Aplikasi membuat backup lokal sebelum penggabungan. Antrean unggahan kosong saat selesai, dan pemeriksaan ID trek, ID favorit, serta isi dan urutan playlist lokal cocok dengan kondisi awal.
- [x] Hentikan paksa dan buka ulang APK debug. Sinkronisasi otomatis kembali berjalan dengan katalog yang sama. Setelah penambahan izin Android `ACCESS_NETWORK_STATE`, WebView mendeteksi perpindahan offline dan online. Perubahan playlist yang disimpan saat perangkat offline terunggah otomatis sekitar 10 detik setelah koneksi kembali. Penghapusan playlist sementara juga terunggah. [Izin jaringan Android](https://developer.android.com/develop/connectivity/network-ops/connecting)
- [x] Verifikasi penggabungan dua arah melalui Drive nyata dengan profil Windows terisolasi dan Galaxy A35. Windows mengubah nama playlist uji saat Android offline. Android mem-pin playlist yang sama saat offline. Setelah koneksi kembali, Android menerima nama baru dan Windows menerima perubahan pin. Kedua perangkat melaporkan **Same catalogue**. Penghapusan playlist uji tersinkron ke Android dan kedua perangkat kembali memiliki 4.742 trek, 118 favorit, dan 3 playlist dengan ID serta isi dan urutan playlist yang cocok.
- [x] Uji pratinjau sambung ulang pada APK debug Galaxy A35 dengan Drive nyata. Progres mencapai 100 berkas diperiksa dalam sekitar 32 detik. Dialog tampil setelah sekitar 71 detik dan kedua kolom menunjukkan 4.742 trek, 118 favorit, 3 playlist, serta 3 edit metadata.
- [ ] Uji perilaku pada kedua perangkat saat token kedaluwarsa atau akses Drive dicabut.
- [ ] Ukur respons UI pada katalog besar di perangkat terpasang. Unggahan awal Android pada uji ini berlangsung 3 menit 53 detik dengan 99 batch. Dua pembacaan 100 trek pada offset 4.600 selama unggahan membutuhkan 184 ms dan 199 ms melalui IPC native. Pengukuran waktu render dan respons interaksi UI masih diperlukan.

Jika verifikasi langsung gagal, periksa apakah kedua perangkat memakai akun uji yang sama. Untuk diagnostik, catat proyek, tipe client, package, sidik jari sertifikat, dan kategori error. Identitas akun dan token tetap di luar log yang diekspor.
