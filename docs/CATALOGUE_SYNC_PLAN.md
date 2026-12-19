# Rencana sinkronisasi katalog

**Status** — Otorisasi Windows dan Android serta pertukaran berkas dua arah melalui Google Drive `appDataFolder` terverifikasi pada 19 Desember 2026.

## Cakupan pertama

Sinkronisasi Windows dan Android mencakup Collections, Favorites, playlist beserta urutan dan keanggotaannya, serta metadata katalog termasuk sumber, edit manual, dan data bawaan untuk reset. SQLite lokal tetap melayani pembacaan dan penulisan aplikasi saat offline. Google Drive menyediakan penyimpanan bersama agar perangkat bisa bertukar perubahan pada waktu berbeda tanpa server Resonance.

Audio offline, cache, histori dan antrean download, sesi playback, Events History, preferensi perangkat, kredensial, dan karakteristik hasil ekstraksi tetap lokal. Jika penghapusan dari Collections diterapkan di perangkat lain, gunakan aturan Catalogue yang sama untuk favorit, playlist, dan pembersihan audio lokal. Penghapusan download saja berlaku di perangkat itu.

## Penyiapan OAuth untuk uji

Gunakan satu proyek pengembangan untuk kedua client. Proyek rilis punya proyek Google Cloud dan client tersendiri. Selama uji, pakai akun Google yang sama di kedua perangkat, dengan katalog uji atau berkas probe sederhana. [Kebijakan proyek dan client OAuth](https://developers.google.com/identity/protocols/oauth2/policies)

1. Buat proyek **Resonance Sync Dev** di [Google Cloud Console](https://console.cloud.google.com/projectcreate). Pilih proyek itu, lalu aktifkan [Google Drive API](https://console.cloud.google.com/apis/library/drive.googleapis.com).
2. Buka **Google Auth Platform → Branding**. Isi nama **Resonance Sync Dev**, email dukungan, dan email kontak. Untuk akun Gmail pribadi dan pengujian lintas akun, pilih **External** dengan status **Testing**. Di **Audience → Test users**, tambahkan akun yang akan dipakai. Otorisasi untuk scope Drive dalam mode Testing kedaluwarsa setelah tujuh hari. [Konfigurasi consent](https://developers.google.com/workspace/guides/configure-oauth-consent) · [Status Testing](https://support.google.com/cloud/answer/15549945)
3. Di **Data Access → Add or remove scopes**, tambahkan `https://www.googleapis.com/auth/drive.appdata`. Scope ini hanya memberi akses ke berkas milik Resonance di `appDataFolder`. [Scope Drive](https://developers.google.com/workspace/drive/api/guides/api-specific-auth) · [Folder data aplikasi](https://developers.google.com/workspace/drive/api/guides/appdata)
4. Di **Clients → Create client**, pilih **Desktop app** dan beri nama **Resonance Windows Dev**. Unduh JSON saat kredensial dibuat. Simpan sebagai `%LOCALAPPDATA%\Resonance\oauth-pilot\desktop-client.json`, di luar repositori. Windows memakai browser sistem, callback loopback `127.0.0.1` dengan port sementara, validasi `state`, dan OAuth PKCE. Simpan refresh token melalui penyimpanan kredensial OS pada implementasi pilot. [OAuth aplikasi desktop](https://developers.google.com/identity/protocols/oauth2/native-app)
5. Buat client **Android** bernama **Resonance Android Debug**. Gunakan package `com.virya.tauri_app.debug` dan SHA-1 sertifikat APK debug yang dipasang. `AuthorizationClient` menggunakan identitas aplikasi Android untuk meminta izin Drive melalui Google Play Services. Build rilis memakai package `com.virya.tauri_app` dan SHA-1 sertifikat penandatangan build yang didistribusikan. [Otorisasi Android](https://developer.android.com/identity/authorization) · [Scope Drive pada Play Services](https://developers.google.com/android/reference/com/google/android/gms/common/Scopes)

Untuk mengulang verifikasi identitas Android, jalankan `apksigner verify --print-certs PATH_TO_APK` dari Android SDK Build Tools terhadap APK yang akan dipasang. Untuk build lokal, `./gradlew :app:signingReport` dari `src-tauri/gen/android` juga menampilkan sertifikat varian yang dikonfigurasi. Utamakan sertifikat APK aktual jika keduanya berbeda. [apksigner](https://developer.android.com/tools/apksigner)

Simpan client secret dan token di luar Git, log, serta pesan. Langkah cloud selesai ketika API aktif, scope dan penguji tercatat, dan kedua client ada dalam proyek yang sama. Pembuktian akses memerlukan consent akun pada masing-masing perangkat dan uji tulis-baca lintas platform.

## Alur data

1. Catalogue menyimpan mutasi domain, nomor urut per instalasi, dan `sync_outbox` dalam satu transaksi. Outbox sync berdiri sendiri agar retensi Events History tidak memengaruhi katalog. Operasi yang diterapkan dari Drive membawa asal sinkronisasi agar tidak diterbitkan ulang atau dihitung sebagai interaksi pengguna lokal.
2. Worker membungkus operasi dalam batch yang sudah lengkap. Setiap operasi memiliki `device_id`, nomor urut, dan versi per perangkat yang sudah diamati saat perubahan dibuat. Upload ulang memakai identitas berkas Drive yang sama, lalu memverifikasi isi jika Drive melaporkan berkas sudah ada. [Drive upload dengan ID tetap](https://developers.google.com/workspace/drive/api/guides/create-file#use_a_pre-generated_id_to_upload_files)
3. Saat pertama bergabung, ambil cursor perubahan sebelum membaca snapshot dan batch. Perangkat yang sudah bergabung membaca Changes API sejak cursor terakhir saat aplikasi dibuka, kembali aktif, jaringan tersambung, atau **Sync now** ditekan. Selama aktif, periode awal yang diusulkan adalah 30–60 detik. Simpan cursor setelah perubahan yang dibacanya selesai diproses atau sudah dicatat secara durabel untuk diterapkan. [Google Drive Changes](https://developers.google.com/workspace/drive/api/guides/manage-changes)
4. Penerima memvalidasi skema, generasi katalog, dan batas ukuran, lalu menerapkan perubahan serta mencatat progres dalam transaksi yang sama. Worker menunda operasi dengan dependensi yang belum tersedia, melewati duplikat, dan melepas transaksi SQLite sebelum operasi jaringan. Batch besar perlu staging dan validasi agar pembatalan atau crash tidak menerapkan sebagian mutasi domain.
5. Setiap perangkat menerbitkan progres terakhir yang sudah diterapkannya secara berurutan untuk tiap pengirim. Saat generasi dan progres cocok, checksum atas proyeksi katalog portable yang diurutkan secara konsisten memverifikasi isi. Perbedaan checksum pada versi yang sama menjeda sync dan menyediakan jalur pemulihan dari salinan yang terverifikasi.

UI membedakan perubahan yang tersimpan lokal, sudah diunggah, dan sudah diterapkan oleh perangkat lain berdasarkan konfirmasi terakhir. Jika B sudah mengunggah `B:8` lalu offline, A dapat mengambil `B:8` dan menyamai versi B saat itu. Jika B masih punya mutasi yang belum sempat diunggah, A baru bisa melihatnya setelah upload berhasil.

## Penggabungan dan pemulihan

| Kasus | Rancangan perilaku |
| --- | --- |
| Perubahan independen | Gabungkan per field dan per entri playlist. Pertahankan identitas YouTube dan UUID playlist. |
| Edit manual bersamaan pada field yang sama | Simpan kedua nilai, tampilkan satu nilai sementara secara konsisten di setiap perangkat, dan terbitkan pilihan pengguna sebagai operasi penyelesaian baru. |
| Edit otomatis dan manual | Pertahankan edit manual saat keduanya terjadi bersamaan. Reset dan penggantian metadata yang diminta eksplisit mengikuti aturan Catalogue dan versi field yang sudah dilihat pengguna. |
| Penghapusan bersamaan dengan edit | Penghapusan Collections atau playlist menang. Penanda penghapusan dan generasi keanggotaan mencegah operasi lama menghidupkan kembali item atau dependensinya. Penambahan ulang eksplisit membuka keanggotaan baru. |
| Perubahan urutan bersamaan | Identifikasi entri playlist secara stabil dan gunakan aturan pengurutan deterministik, termasuk ketika entri yang sama dipindahkan di dua perangkat. |
| Undo setelah perubahan dari perangkat lain | Terapkan sebagai operasi baru pada perubahan aslinya. Minta penyelesaian jika field terkait sudah ditulis ulang, agar katalog lain tidak ikut dikembalikan ke snapshot lama. |
| Dua katalog sudah terisi | Tampilkan preview dan gabungkan berdasarkan ID. Playlist bernama sama dengan UUID berbeda tetap ada. |
| Perubahan massal atau data Drive hilang | Buat backup sebelum perubahan massal. Jika riwayat, snapshot, atau folder hilang, jeda sync dan pertahankan katalog serta outbox lokal. |

Pertahankan batch pada rilis pertama. Pemangkasan memerlukan snapshot terverifikasi dengan progres dan penanda penghapusan, serta jalur bergabung ulang yang mempertahankan perubahan lokal perangkat lama. Reset katalog lintas perangkat perlu desain pergantian generasi dan konfirmasi eksplisit sebelum ditambahkan.

## Milestone dan verifikasi

- [x] Verifikasi package dan SHA-1 dari APK debug yang terpasang pada perangkat pilot.
- [x] Verifikasi bahwa ekspor client Desktop dan Android memakai ID berbeda dalam proyek Google Cloud yang sama. Ekspor Android tidak memuat package atau SHA-1. Konfigurasi tersebut diuji melalui persetujuan Android.
- [x] Uji consent di browser Windows, pertukaran kode OAuth, dan permintaan baca Drive `appDataFolder`.
- [x] Uji otorisasi native Android melalui `AuthorizationClient` di build debug Resonance dengan akun Google yang sama. Windows dan Android masing-masing membuat berkas sintetis di `appDataFolder`, lalu perangkat lain memverifikasi nama dan isi berkas. Kedua berkas dibersihkan setelah uji.
- [ ] Verifikasi penemuan perubahan dengan cursor, upload ulang, pembaruan token, dan penolakan izin.
- [ ] Uji inti Catalogue Sync dengan Drive tiruan. Jalankan pengujian unit untuk aturan penggabungan dan pengujian integrasi untuk batch terbalik, duplikat, dua perangkat offline, database penuh, dan restart di tengah penerapan.
- [ ] Tambahkan koneksi di Settings, preview penggabungan awal, progres per perangkat, dan pemulihan. Uji perubahan massal dan respons UI pada katalog besar di Windows dan Android.

Lanjutkan implementasi katalog setelah akses `appDataFolder` lintas platform terbukti. Jika pilot gagal, periksa apakah kedua perangkat memakai akun uji yang sama. Untuk diagnostik, catat proyek, tipe client, package, sidik jari sertifikat, dan kategori error. Identitas akun dan token tetap di luar log yang diekspor.
