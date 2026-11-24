# Arsitektur Resonance

Implementasi desktop sampai Phase 3 berfokus pada YouTube dan YouTube Music. [PROJECT_SPEC.md](PROJECT_SPEC.md) menjadi sumber cakupan/verifikasi; [README](../README.md) menjelaskan penggunaan dan build.

Urutan pemisahan modul dan progresnya dicatat di [ARCHITECTURE_TRANSITION.md](ARCHITECTURE_TRANSITION.md).

## Komponen

Resonance adalah monolit modular desktop. SvelteKit menangani UI dan interaksi sesi, sementara Tauri menggabungkan katalog, pengelolaan aset, integrasi sumber, dan fitur desktop dalam satu proses native. Struktur ini memungkinkan katalog dan aset diakses tanpa layanan eksternal serta menjaga transaksi katalog lokal di SQLite.

```mermaid
flowchart LR
  UI[SvelteKit pages] --> PlaybackUI[Playback queue and controls]
  UI --> DownloadUI[Download queue and settings]
  UI --> IPC[Tauri commands]
  PlaybackUI --> IPC
  DownloadUI --> IPC
  PlaybackUI --> Sessions[IndexedDB and localStorage]
  DownloadUI --> Sessions
  IPC --> Catalogue[Catalogue]
  IPC --> Storage[Media Storage]
  IPC --> Undo[Undo journal]
  Catalogue --> DB[SQLite WAL + FTS5]
  Storage --> DB
  Catalogue --> Storage
  Undo --> Catalogue
  Undo --> Storage
  IPC --> Online[Online browsing]
  IPC --> Playback[Playback]
  IPC --> Downloads[Downloads]
  IPC --> Actions[Catalogue actions]
  IPC --> AI[LLM Metadata Extractor]
  Online --> Resolver[YouTube Resolver]
  Playback --> Resolver
  Downloads --> Resolver
  AI --> Resolver
  AI --> Catalogue
  AI --> DB
  Resolver --> Music[YouTube Music metadata]
  Resolver --> Extractors[yt-dlp / NewPipe]
  Online --> Catalogue
  Actions --> Catalogue
  Actions --> Downloads
  Downloads --> Catalogue
  Downloads --> Storage
  Playback --> Proxy[Loopback proxy]
  Proxy --> CDN[YouTube audio CDN]
  Proxy --> Storage
  Storage --> Assets[Managed audio and covers]
  UI --> Audio[HTMLAudioElement]
  Audio --> Proxy
  IPC --> Desktop[Window / Tray / Media keys]
```

Setup Tauri di `src-tauri/src/lib.rs` merakit Catalogue, Media Storage, YouTube Resolver, LLM Metadata Extractor, Playback, dan Downloads untuk profil yang sama. `catalogue/` menangani query, FTS, keanggotaan, playlist, favorit, Recents, dan backup. `media_storage/` menangani audio offline, cover, cache, manifest, staging, audit, dan penggunaan disk. `catalogue_actions.rs` mengoordinasikan pembatalan transfer saat aset atau anggota Collections dihapus. Di frontend, `catalogue-query.ts` menyediakan kontrak baca bertipe untuk paging dan lookup, dan hasil halaman dimiliki store fitur yang menampilkannya. [Tauri State Management](https://v2.tauri.app/develop/state-management/)

`persistence.rs` membuka koneksi ke database profil yang sama untuk kedua modul. Catalogue memberikan koneksi baca yang sama ke Media Storage untuk mengisi status offline, dan memberikan transaksi yang sama saat menjadwalkan penghapusan aset. `history.rs` mengoordinasikan Undo lintas modul melalui jurnal perubahan. Cache mendaftarkan identitas sumber melalui Catalogue saat aset baru perlu dicatat.

| Data | Sumber utama |
| --- | --- |
| Keanggotaan Collections, favorit, playlist, edit metadata, Recents, dan Undo katalog | SQLite |
| Availability offline | Baris aset SQLite yang cocok dengan file terkelola. Manifest mendukung pemulihan publikasi. |
| Rencana dan histori download | IndexedDB. Transfer aktif dan publikasi aset dimiliki native. |
| Antrean playback dan checkpoint yang sesuai | IndexedDB. localStorage menyimpan checkpoint terkini untuk revisi yang sudah dipublikasikan. |
| Preferensi dan posisi navigasi | Penyimpanan WebView. Posisi navigasi berlaku selama sesi jendela, termasuk reload. |

Rodio, scanner folder, pemutaran path eksternal dan penulisan tag audio dihapus. HTMLAudioElement memutar sumber online maupun aset internal melalui proxy yang sama. Lofty hanya digunakan untuk validasi gambar dan membaca cover download lama saat migrasi, tidak menulis audio.

## Identitas dan database

Track memakai `id = youtube:<video ID>` serta `youtubeId` yang peka kapitalisasi. `source` tetap youtube meskipun `filePath` tersedia. Collections menjadi induk koleksi: Favorite, penambahan ke playlist, dan Download otomatis menambahkan keanggotaan Collections. Unfavorite atau penghapusan dari playlist mempertahankan Collections. Streaming, queue, cache playback dan riwayat tidak menambahkan Collections. Edit metadata pribadi memerlukan keanggotaan Collections dan divalidasi dalam transaksi native sebelum penulisan apa pun.

Track memisahkan `rawTitle` untuk identitas sumber dari judul katalog. Editor katalog menyimpan daftar judul per bahasa, nama artis, dan deskripsi konteks. Judul dari YouTube yang belum memiliki label bahasa menggunakan `unknown`. Album hanya diambil dari YouTube Music untuk ID video yang sama. Schema 10 memulihkan hasil AI lama ke snapshot sumber, menghapus proposal lama dan usage, serta membangun ulang indeks pencarian. Migrasi membuat backup SQLite terlebih dahulu dan menjaga edit manual pada trek yang belum pernah diekstrak, playlist, favorit, dan audio offline.

Migrasi schema 3 menginisialisasi judul sumber dari judul lama dan mengosongkan artist pada track lama tanpa edit pribadi karena asal artist/uploader tidak dapat dibedakan. Artist pada track yang pernah diedit di katalog native dipertahankan agar edit pribadi tidak hilang. FTS diperbarui dalam transaksi yang sama, tanpa mengubah audio, membership, favorit, atau playlist. Impor snapshot legacy dan pemulihan sesi juga tidak mempercayai artist tanpa identitas metadata baru. Jika judul lama sudah diedit, judul sumber aslinya tidak dapat direkonstruksi; lookup Music berikutnya menggantikannya saat lagu ditemukan atau diputar.

Database `music-library/data/local.db` memakai SQLite WAL, foreign keys, busy timeout, transaksi dan prepared statements. Tabel tracks menyimpan snapshot metadata serta kolom terindeks untuk membership/sort. FTS5 unicode61 mengindeks judul/artis/album; input pencarian diubah menjadi token prefix yang dikutip, bukan SQL/FTS mentah. Relasi playlist menyimpan ID video dan posisi, sehingga edit metadata berlaku pada semua playlist. Katalog playlist hanya mengirim ringkasan jumlah/durasi/artwork, bukan seluruh track.

Satu snapshot baca WAL mencakup count, baris, dan referensi aset pada satu halaman. Lookup batch juga berbagi satu koneksi dan snapshot. Operasi yang membaca lalu mengubah state dalam satu transaksi, seperti edit metadata dan publikasi aset, memakai `BEGIN IMMEDIATE` untuk memperoleh giliran writer sebelum membaca. Hash dan I/O transfer dikerjakan di luar transaksi writer. Snapshot berlaku per permintaan, sehingga perubahan katalog di antara dua query offset dapat menggeser posisi track pada halaman berikutnya. [SQLite WAL](https://www.sqlite.org/wal.html) [Isolasi SQLite](https://www.sqlite.org/isolation.html)

Operasi sinkron database/hash/filesystem dipanggil melalui `spawn_blocking`. Query track dibatasi 200 item dan import 250 item per IPC. Collections, Favorites, Downloaded, dan detail playlist memakai paging dan virtualisasi. Cache frontend untuk status track dibatasi 2.000 item dan mengabaikan lookup yang berpotensi mengganti mutasi lebih baru. Riwayat pemutaran memuat 100 track, cover 128 item/8 MiB dengan empat pembacaan bersamaan. Request revision mencegah query lama mengganti hasil baru. Halaman sebelumnya tetap tampil selama query berikutnya.

Artwork di daftar track, playlist, queue dan semua mode player memakai komponen yang sama. Urutannya adalah sidecar lokal jika tersedia, cover metadata YouTube Music, lalu thumbnail video dengan ID yang sama jika cover gagal dimuat. Jika semua sumber gagal (termasuk byte gambar rusak), ikon placeholder menggantikan elemen gambar. Setiap URL dicoba sekali per set sumber; perubahan judul/status tidak mengulang URL gagal, sedangkan perubahan sumber/track mengizinkan percobaan baru. Gambar remote tidak mengirim Referer dan decoding berjalan asinkron; daftar tetap memakai lazy loading.

Play/queue seluruh playlist merupakan aksi eksplisit: frontend mengambil beberapa halaman dengan yield antarbatch, lalu memasukkan satu batch ke queue agar Queue Next/Last mempertahankan urutan. Ini tetap membutuhkan memori sesuai panjang queue yang diminta pengguna.

## Penyimpanan aset

Root memakai `app_local_data_dir()/music-library`. Direktori sumber adalah `downloads/youtube/<dua karakter hash>/<SHA-256 ID video>`; hash ID mempertahankan perbedaan kapitalisasi di filesystem Windows. Nama file audio adalah SHA-256 byte audio ditambah ekstensi sumber. Satu direktori sumber menyimpan satu audio, `manifest.json`, serta cover JPEG/PNG jika tersedia.

Proses memegang lock OS eksklusif pada `.instance.lock` selama profil terbuka. Lock diperoleh sebelum database, maintenance, dan WebView dimulai, sehingga mutex aset dan generation memiliki satu pemilik proses. Proses kedua dengan root yang sama keluar tanpa membuka jendela baru. OS melepas lock saat proses berakhir, termasuk setelah penghentian paksa. File lock tetap berada di profil.

Manifest mencatat video ID, digest, ekstensi, content type, ukuran, pin download dan nama cover. Metadata lagu berada di database. Audio tidak ditranscode, diubah tag-nya atau diinject cover. Format MP3/FLAC/WAV lama dapat dimigrasikan sebagai byte asli, sedangkan download baru menggunakan format stream sumber. Download tidak menawarkan folder atau format pilihan.

Publikasi menghitung SHA dengan buffer 64 KiB, mengambil mutex aset, memeriksa generation sumber, lalu menulis temporary file/sync sebelum publikasi audio dan manifest. Database aset diperbarui setelah manifest. Jika proses berhenti di antara manifest dan commit database, publikasi berikutnya dapat memulihkan manifest valid. Aset yang terpotong tidak digunakan ulang; publikasi memperbaikinya. Tidak ada klaim transaksi atomik lintas SQLite dan filesystem.

Mutex per video menyatukan download bersamaan. Cache dan download memakai objek sama; promosi mengubah status pin tanpa menyalin atau memodifikasi audio. Aset lengkap diverifikasi ukuran sebelum digunakan ulang. File sementara download berada di staging; file staging lama dibersihkan setelah restart. File yang tidak lagi direferensikan oleh publikasi di direktori sumber dibersihkan setelah commit.

## Cache dan penghapusan

Cache memiliki dua batas yang berlaku bersamaan: 500 track dan 5 GB (1024³ byte) secara default; masing-masing 0 menonaktifkan batas tersebut. LRU menghapus aset tanpa pin sampai kedua batas terpenuhi. Audio tunggal yang melebihi batas ukuran tidak dicache. Settings memisahkan jumlah/ukuran byte audio cache dan download offline. `track_batch` dengan aksi `delete-download` membatalkan transfer sumber, menaikkan generation dan menghapus aset/cover tanpa mengubah Collections, favorit, playlist atau riwayat; publikasi lama tidak dapat mengembalikan download tersebut.

Settings menyediakan `clear_audio_cache` untuk menghapus seluruh aset tanpa pin, tanpa mengubah preferensi cache, keanggotaan Collections atau download offline. Clear dan publikasi transfer diserialisasi dengan generation guard bersama; transfer yang dimulai sebelum clear tidak dapat mengisi ulang cache. I/O tetap berjalan pada blocking pool. Frontend mengantrekan clear bersama konfigurasi cache, menggabungkan klik berulang, menampilkan progress dan memperbolehkan retry setelah toast error.

Proxy dapat menyimpan transfer playback lengkap yang sama sambil mengirim chunk ke player, tanpa buffering seluruh audio. Hanya transfer lengkap dengan ukuran yang sesuai dipublikasikan. Respons parsial tidak menjadi cache lengkap. LRU hanya menghapus aset tanpa pin; menonaktifkan cache menghapus cache biasa tetapi mempertahankan download eksplisit. Status cache menghitung aset tanpa pin; ukuran download menghitung audio dengan pin secara terpisah, tanpa menghitung byte objek yang sama dua kali. Ukuran ini tidak termasuk cover, manifest dan database.

Remove from library membatalkan job download sumber tersebut, mengosongkan membership dan status favorit, menghapus relasi dari semua playlist, menaikkan generation dan menghapus referensi aset dalam transaksi. Indeks youtube_id pada relasi playlist membatasi pencarian relasi yang harus dihapus. Direktori audio/cover/manifest masuk antrean cleanup. Transfer yang dimulai sebelum remove gagal saat publikasi karena generation berbeda, termasuk jika lagu segera ditambahkan kembali. Persiapan job yang sudah dibatalkan tidak boleh menghidupkan kembali membership.

Cleanup hanya menerima path direktori sumber terkelola. File Windows yang sedang dipakai dapat tertunda; maintenance mencoba lagi setiap 15 detik dan sebelum publikasi sumber tersebut. Publikasi baru ditahan sampai cleanup lama selesai. Riwayat tetap ada dan dapat kembali memakai stream. File eksternal pengguna tidak menjadi target cleanup.

## Migrasi

Saat membuka profil, aplikasi membaca versi SQLite melalui koneksi hanya-baca. Jika versinya lebih tinggi daripada yang didukung aplikasi, startup berhenti sebelum memasang tabel atau trigger dan sebelum mengganti mode jurnal.

Upgrade skema SQLite ke versi 2 berjalan sekali dalam transaksi: favorit, isi playlist, dan download eksplisit lama yang belum menjadi anggota dimasukkan ke Collections tanpa menghapus referensi pengguna. Trigger Favorite dan penambahan relasi playlist menegakkan keanggotaan yang sama untuk mutasi biasa maupun import lama. Marker versi mencegah startup berikutnya memulihkan lagu yang sudah dihapus pengguna.

`library_migration` lebih dahulu memindahkan cache aplikasi lama jika ada, kemudian memeriksa marker migrasi. Index cache rusak dipertahankan dan tidak menghalangi migrasi katalog. Cache yang sukses dipindahkan dibersihkan dari lokasi cache lama dan mengikuti limit cache baru.

Frontend membaca data v1 di localStorage serta snapshot IndexedDB. ID YouTube eksplisit dipertahankan; file download lama tanpa ID hanya dikenali jika namanya tepat berupa video ID dan berada langsung di folder download lama yang dikenal. File lokal lain dikecualikan. Track dideduplikasi sebelum import, flags digabungkan, riwayat dan relasi playlist dipertahankan. Pengumpulan dan import besar memberi yield ke UI.

Download lama disalin ke aset internal, termasuk cover tertanam yang dapat dibaca, tanpa menulis atau menghapus file asal. Playlist dimigrasikan maksimal 200 track per panggilan dan mempertahankan urutan. Marker selesai ditulis setelah semua tahap berhasil. Import dan batch relasi aman diulang; data v1 tetap ada sebagai cadangan. Jika migrasi gagal, katalog yang sudah tersimpan tetap dapat dibuka dan kegagalan ditampilkan melalui toast; startup berikutnya mencoba lagi.

Frontend membuka query katalog setelah percobaan migrasi selesai. Recents dan playlist dimuat secara independen, sehingga kegagalan salah satu pembacaan tidak menahan Collections. Rekonsiliasi otomatis Downloads menunggu migrasi agar state aset lama sudah tersedia untuk verifikasi. Sinkronisasi konfigurasi cache dan close behavior ke native menunggu preferensi tersimpan dibaca.

Setelah mutasi katalog, frontend menyegarkan ringkasan playlist, tampilan trek, dan statistik cache secara independen. Kegagalan membaca playlist tetap mengizinkan pembaruan antrean dan rekonsiliasi unduhan. Saat memulihkan backup, UI mengonfirmasi keberhasilan begitu impor native selesai dan melaporkan kegagalan pembacaan lanjutan secara terpisah.

## Integrasi online

Modul native `src-tauri/src/youtube_resolver/` menangani pencarian track dan artist, katalog channel, pengambilan metadata dan deskripsi video, resolusi URL audio, serta diagnostik extractor. Tauri membuat satu resolver di `lib.rs` dan berbagi handle beserta cache metadata YouTube Music dengan Explore, Playback, Downloads, dan ekstraksi AI.

`online.rs` menggabungkan hasil resolver dengan data Catalogue untuk pencarian dan pengayaan metadata sumber. Resolver bisa diuji langsung dengan fixture subprocess dan HTTP tanpa database atau WebView.

`src-tauri/src/playback/` menangani pemilihan antara audio tersimpan dan sumber YouTube, siklus prebuffer, serta proxy loopback. `src/lib/playback/` menangani pemutar, queue, shuffle/repeat, dan sesi. Catalogue memperbarui tampilan metadata melalui queue, yang mempertahankan identitas setiap kemunculan.

Playback native memiliki satu persiapan audio aktif dan mengingat delapan ID pembatalan terakhir untuk menangani pesan IPC yang tiba di luar urutan. Di WebView, elemen audio lama tetap menangani akhir lagu dan pemulihan stream jika pemuatan lagu pengganti gagal. Explore dan Playback menerapkan hasil pengayaan hanya selama objek trek yang diminta masih berlaku. Edit katalog yang terjadi selama permintaan berjalan mendapat prioritas. Saat sesi dipulihkan, setiap kemunculan lagu aktif memperoleh metadata terbaru dari checkpoint yang telah dihidrasi dan mempertahankan ID antreannya.

`src-tauri/src/downloads/` memiliki registrasi job aktif, pembatalan, transfer audio dan cover, serta batas transfer per sumber dan global. Catalogue memvalidasi kelayakan dan mencatat keanggotaan. Media Storage memeriksa generasi sumber dan menerbitkan aset. `src/lib/downloads/` menangani penjadwalan persisten, kebijakan auto-download, retry dan UI. Persistensi Playback dan Downloads memakai fungsi bersama untuk menyimpan metadata tampilan trek tanpa path privat dan URL stream yang kedaluwarsa.

Pencarian selalu mencakup YouTube Music dan YouTube, Music lebih dahulu, exact-ID dedup dan hasil parsial ketika satu katalog gagal. Adapter search memiliki fallback yt-dlp ke NewPipe. Resolusi playback/download berlomba melalui kedua extractor termasuk probe stream; hasil valid pertama dipakai dan future/proses lain dibatalkan. Tidak ada API resmi, API key atau konfigurasi provider.

Metadata menggunakan endpoint anonim Music WEB_REMIX, lalu extractor Music dan bridge NewPipe. Hanya video ID yang sama diterima. Cache metadata 128 lagu/15 menit; respons HTTP maksimum 4 MiB dan timeout 12 detik. Explore memperkaya hasil dengan maksimal tiga lookup bersamaan. Edit metadata katalog dilindungi dari overwrite hasil remote berikutnya.

Subprocess memakai path resource absolut, tanpa shell/config/plugin pengguna. yt-dlp memakai Deno bawaan; NewPipe memakai JRE bawaan dengan heap maksimum 128 MiB. Bridge memakai classpath relatif terhadap resource untuk menghindari ClassNotFoundException pada canonical Windows path. Build mengunci versi/checksum, memverifikasi unduhan dan menyertakan notices/source bridge.

Downloads (`/downloads`) memiliki chip Downloaded (default) dan Download History. Downloaded memakai query offline Collections di SQLite dengan pencarian/paginasi maksimal 200 track, bukan membaca riwayat job; hasilnya tidak menimpa snapshot Collections. Download History dipilih melalui `?tab=history`, sehingga reload mempertahankan chip aktif, dan mengelola antrean persisten bersama dengan dua transfer aktif, deduplikasi YouTube ID, pembatalan dan retry. Navigasi chip mendukung keyboard panah/Home/End. Menghapus riwayat tidak mengubah aset offline. Download playlist memakai pagination katalog dan melepas event loop saat menambah antrean. Riwayat selesai dibatasi 100 job; daftar divirtualisasi. Native mengakui registrasi job sebelum resolve sehingga cancel yang berlomba dengan registrasi dapat diulang, membatasi update progress 200 ms dan menghentikan koneksi tanpa data setelah 30 detik. Menghapus download tetap mempertahankan Collections.

Download dibatasi dua job dan diserialisasi per video, memakai staging, progress serta pembatalan. Cache lengkap dipromosikan langsung; bila tidak ada, audio dari CDN disimpan dalam encoding sumber. Cover dibatasi 5 MiB/12 detik dengan host/redirect allowlist. Kegagalan cover mempertahankan audio yang sukses.

Proxy bind 127.0.0.1 dengan port acak dan token UUID. Upstream harus HTTPS googlevideo.com, redirect maksimum tiga dan header extractor yang diizinkan. Registry dibatasi delapan token/enam jam. Signed URL tidak disimpan sebagai identitas track. File internal mendukung HTTP range/416 untuk seek offline. Jika stream gagal, player mencoba provider alternatif dan memulihkan posisi; retry dibatasi.

### Pengayaan metadata dengan AI

Konfigurasi, antrean, dan jurnal pemakaian disimpan di SQLite. Pengisian antrean otomatis mencakup trek Collections yang kekurangan judul musik atau artis. Versi katalog 10 memulihkan trek hasil AI dari snapshot YouTube, menyederhanakan edit manual yang tersisa, membersihkan usulan dan jurnal pemakaian, serta membangun ulang indeks pencarian dalam transaksi. Permintaan manual yang masih menunggu dipertahankan. Versi 11 menambah state Batch. Snapshot SQLite sebelum migrasi tetap memakai retensi yang sama.

`llm_metadata/` mengelola konfigurasi, job, proposal, review, dan usage melalui `MetadataStore`. Worker menyimpan respons provider untuk direview. Saat konfirmasi, modul memvalidasi token, status proposal, dan keanggotaan Collections dalam transaksi yang sama dengan penulisan metadata efektif oleh Catalogue. `catalogue/metadata.rs` menyimpan snapshot sumber, menerapkan edit pengguna dan field proposal yang terisi, lalu mencatat Undo. Trigger FTS menyelaraskan judul multibahasa dengan isi katalog. Undo atas konfirmasi mengembalikan metadata lama sehingga proposal kembali tersedia untuk direview.

Migrasi di `persistence/metadata_migration.rs` mengoordinasikan skema antrean, indeks kelayakan, dan indeks pencarian dalam satu transaksi profil.

Worker mengambil judul dan deskripsi video berdasarkan ID YouTube dengan yt-dlp dan memakai NewPipe sebagai cadangan. Prompt mengirim dua teks tersebut dan menghasilkan judul berlabel bahasa, nama performer, dan deskripsi konteks. Album berasal dari metadata YouTube Music ketika tersedia. Respons divalidasi sebelum review. API key disimpan per profil melalui penyimpanan kredensial OS. IPC hanya mengembalikan status ketersediaan key.

Metadata Manager mencari semua model lewat katalog text-to-text OpenRouter dan memuat endpoint per model sesuai pilihan. Otomatis mengikuti routing OpenRouter. Pilihan provider eksplisit menggunakan tag endpoint yang tepat. Kontrol reasoning mengikuti tingkat, status mandatory, dan dukungan token budget yang dilaporkan. Biaya input, output, cache read, dan cache write ditampilkan sebagai tarif dasar per satu juta token. Output dibatasi 16.384 token atau batas endpoint yang lebih rendah. Aplikasi memilih JSON Schema, JSON Object, atau prompt JSON sesuai kemampuan endpoint, kemudian memvalidasi hasilnya. [Models](https://openrouter.ai/docs/api/api-reference/models/get-models) [Endpoints](https://openrouter.ai/docs/api/api-reference/endpoints/list-endpoints) [Provider selection](https://openrouter.ai/docs/guides/routing/provider-selection) [Reasoning](https://openrouter.ai/docs/guides/best-practices/reasoning-tokens)

Varian Batch memakai satu permintaan per trek, maksimal empat pekerjaan remote aktif. SQLite menyimpan ID remote dan konfigurasi yang dipakai. Worker mengecek status terjadwal dan melanjutkan setelah restart. Gangguan saat submit yang belum memberikan ID membutuhkan pemeriksaan di OpenRouter sebelum retry manual karena batch mungkin sudah diterima. Hasil biasanya tersedia dalam 24 jam dan beberapa provider mempunyai jendela 96 jam. OpenRouter menyimpan data Batch selama 30 hari. [Batch API](https://openrouter.ai/docs/guides/features/batch-api)

Satu worker memprioritaskan polling Batch yang sudah jatuh tempo dan permintaan manual. Token pekerjaan melindungi dari hasil usang setelah lagu dihapus atau pekerjaan diganti. Jurnal mencatat jumlah token, biaya, serta model dan provider aktual saat dilaporkan. Usulan yang disetujui mengisi bidang yang kurang dan memperkaya variasi judul sambil mempertahankan judul YouTube Music sebagai canonical jika tersedia. Ekstraksi dari editor dapat mengganti judul, artis, serta deskripsi konteks. FTS mengindeks semua varian judul yang disetujui. Perubahan masuk sebagai satu langkah Undo dan ikut dalam backup katalog. Pilihan bahasa judul berlaku pada daftar trek, antrean, dan player.

## UI, playback dan desktop

Home (`/`) menyiapkan ruang rekomendasi. Collections (`/collections`) adalah katalog tersimpan yang sebelumnya bernama Library. Library (`/library`) menjadi hub Recents, Collections, Favorites, Playlists dan Downloads. Downloads diakses melalui hub Library, tanpa pintasan tersendiri di sidebar desktop. Navigasi utama Home/Explore/Library/Settings dibagi melalui `navigation.ts` antara sidebar/rail desktop dan bottom bar mobile (<768 px). Semua kategori dan detail playlist mempertahankan status aktif Library. Player berada di atas bottom bar; expanded/mini player menyembunyikannya.

Player bar di bawah 768 px memakai mode ringkas; Favorite tersedia mulai 375 px. Tablet mulai 768 px memakai grid desktop dengan kolom kiri/kanan simetris agar playback berada di tengah, tanpa panel expanded. Badge status pasif 10 px berada di kanan atas judul, tetap utuh setelah elipsis; Favorite mengikuti informasi lagu. Pada mobile, ketukan informasi lagu atau swipe naik dari seluruh player bar membuka panel penuh yang dimulai dari atas dan bisa di-scroll: header Now Playing/menu aksi, cover, judul dengan Favorite/queue berdampingan, seekbar, lalu playback. Expanded player tidak memiliki volume; Settings mengontrol `player.volume` yang sama dengan bar dan checkpoint sesi. Menu aksi track dibagi dengan TrackTable agar aturan Collections/offline konsisten. State panel memakai shallow history SvelteKit: Back menutup, Forward membuka kembali, route/playback tetap berjalan. Panel memerangkap fokus, membuat latar inert dan memulihkan fokus. Swipe turun menutup hanya jika dimulai saat panel berada di atas; selain itu scroll native tetap berfungsi. Slider, gerakan horizontal dan gesture dibatalkan tidak mengubah panel; swipe pada tombol tidak memicu klik tambahan. Queue drawer berada di atas expanded player tanpa mengubah shallow history panel; selama drawer terbuka player menjadi inert. Menutup drawer dengan klik luar, Esc atau drag turun mengembalikan expanded player dan fokus tombol queue. Resize ke 768 px menutup panel. Rust menyimpan mode mini desktop dan ukuran jendela penuh. Saat WebView dimuat ulang, UI membaca mode jendela dari `desktop_status`. Slider volume bar maksimal 128 px; Settings menyediakan slider tersendiri. Bar tablet/desktop dan mini player menempatkan tombol Track actions (`...`) tepat di kanan queue, memakai menu aksi lagu yang sama. Tombol dinonaktifkan tanpa lagu terpilih; kolom opsi dapat menyusut tanpa menggeser pusat playback. Pada compact mobile tombol ini tersembunyi bersama opsi volume/queue; expanded tetap memakai tombol di header.

Kegagalan sumber diklasifikasikan konservatif: private, dihapus, pembatasan, koneksi, tools, atau tidak diketahui. Resolve hanya mengulang sekali untuk koneksi sementara; HTTP 403 generik tidak dianggap bukti private. Toast menyediakan Retry/Skip; entry gagal dikecualikan dari navigasi otomatis dan sumber permanen dari seluruh duplikat sampai retry manual atau queue baru.

Setiap kemunculan lagu di queue memiliki `queueEntryId` UUID terpisah dari ID YouTube. Navigasi, shuffle, history, remove, dan key virtual list memakai identitas kemunculan; pengayaan metadata tetap dibagikan berdasarkan sumber tanpa mengganti ID entry. Snapshot sesi mempertahankan ID tersebut; sesi lama diberi ID saat dipulihkan.

Chip Downloaded di Downloads menerapkan filter download eksplisit di SQLite sebelum menghitung jumlah dan membagi halaman. Collections, Favorites, Recents, dan detail playlist menampilkan trek streaming maupun download. Saat navigator melaporkan offline, queue hanya memilih file cache/download yang benar-benar ada, tanpa memanggil metadata/extractor. `available_audio_ids` memeriksa ID sumber yang relevan bagi tindakan playback, maksimal 200 ID unik per permintaan, lewat lookup indeks aset dan pemeriksaan file pada worker blocking. Playback memeriksa ulang file lagu yang akan diputar. `resolve_stream` juga menolak akses jaringan jika `offlineOnly` aktif. Skip menampilkan toast info dan antrean tanpa audio tersedia berhenti, termasuk mode repeat. Play All memilih lagu pertama yang tersedia, atau lagu tersedia acak saat shuffle aktif.

Player membedakan loading awal, buffering, playing, paused, error dan idle. waiting/stalled mengaktifkan spinner Play/Pause tanpa mengubah posisi; pause tetap bisa digunakan saat buffering. Watchdog memeriksa kemajuan tiap detik: empat detik tanpa kemajuan menandai buffering, 15 detik memicu satu pemulihan sumber pada posisi terakhir. Sumber pengganti yang kembali macet menjadi error, tanpa loop retry; pause/stop/revisi sumber membatalkan kelanjutan yang sudah usang. Retry manual setelah error melanjutkan posisi terakhir; lagu yang selesai normal dimulai dari awal.

Dalam 20 detik terakhir playback aktif, satu kandidat berikutnya dipersiapkan. Peek shuffle tidak mengonsumsi pilihan; repeat-one memilih sumber sekarang, repeat-queue membungkus antrean. Perubahan urutan/isi queue, shuffle, repeat, pause, seek menjauh dari akhir, offline atau unmount membatalkan persiapan. Native memakai request ID dan watch cancellation untuk menghentikan resolver/probe/buffer, termasuk cancel sebelum registrasi. Buffer prefix maksimum 256 KiB, timeout 12 detik, masa simpan frontend 60 detik; tidak menulis cache atau meneruskan download spekulatif. Saat dikonsumsi, proxy memakai ulang prefix dan meminta range sisanya; cache penuh baru boleh dipublikasikan setelah playback dimulai. Kegagalan persiapan kembali ke resolve biasa.

Radio YouTube Music mengisi Up Next dari lagu pembuka antrean lewat satu halaman anonim `WEB_REMIX` per permintaan. Resolver memakai watch queue dan token kelanjutan yang diterbitkan YouTube Music. Playback menampilkan maksimal 10 saran, menyimpan sisa satu halaman, dan meminta halaman berikutnya saat persediaan turun di bawah tiga trek. Saran dideduplikasi dengan YouTube ID dari antrean utama dan saran terbaru. Penggantian antrean membuang hasil lama dan hanya satu permintaan radio berjalan pada satu waktu. Saat kelanjutan habis, radio bisa mulai dari trek rekomendasi terakhir yang berhasil diputar. Token berulang, tiga halaman berturut-turut tanpa trek baru, atau kegagalan sumber membatasi pengambilan lanjutan. Jika halaman sedang diambil saat lagu terakhir selesai, playback menunggu maksimal dua detik untuk saran.

Up Next hanya dikonsumsi otomatis ketika Playing Tracks habis sesuai urutan atau siklus shuffle dan repeat mati. Memilih saran langsung menambahkannya ke akhir Playing Tracks dengan `queueEntryId` baru dan memutarnya. Mode offline membatasi saran yang bisa diputar ke aset setempat. Saran menunggu disimpan selama sesi radio. Setelah dipindahkan, trek mengikuti mekanisme checkpoint antrean biasa. [Rujukan protokol radio ytmusicapi](https://github.com/sigma67/ytmusicapi/discussions/891)

Command player diserialisasi dan memakai generation guard. Sumber baru disiapkan dengan volume nol sebelum sumber sebelumnya dihentikan; kegagalan persiapan mempertahankan playback lama. Stop membatalkan load tertunda. Seek tetap tersedia setelah queue selesai. Error memakai toast; persiapan audio memakai spinner tombol Play.

Perubahan metadata katalog memperbarui setiap kemunculan lagu di antrean, lagu aktif, riwayat Previous, dan kandidat shuffle dengan mempertahankan `queueEntryId`. Jika pemeriksaan audio offline gagal, pemutar mempertahankan pilihan aktif sehingga pengguna bisa mencoba lagi.

Perubahan susunan antrean playback ditulis secara asinkron ke IndexedDB per chunk 200 lagu dengan yield ke UI. Setelah chunk lengkap, header IndexedDB memublikasikan revisi antrean bersama checkpoint (lagu terpilih, posisi, volume, shuffle/repeat, status play, dan maksimal 100 riwayat Previous). Jika `queueEntryId`, sumber, dan urutannya tetap sama, perubahan metadata hanya menulis chunk yang isi tersimpannya berubah. Chunk tersebut, revisi metadata, dan checkpoint dipublikasikan dalam satu transaksi. Perubahan badge atau path lokal saja tidak menulis chunk. Posisi juga ditulis ke localStorage tiap lima detik serta saat unload, pagehide, perubahan visibility, dan sebelum full reload Vite. Pemulihan memakai checkpoint localStorage jika revisi antrean dan metadata cocok, atau checkpoint IndexedDB jika salah satu revisi berbeda. Snapshot lama tetap bisa dibaca. Snapshot menyimpan ID YouTube dan metadata tampilan tanpa path privat atau URL stream/proxy sementara. Startup mencoba menghidrasi lagu terpilih dari katalog native. Aksi pengguna yang datang selama pemulihan dipertahankan. Reload melanjutkan sesi aktif dari posisi tersimpan. Peluncuran baru memulihkan sesi paused dan menunggu Play sebelum resolusi stream.

TrackTable memakai scroller halaman utama sehingga baris terakhir tidak tertutup player; QueueDrawer memakai scroller sendiri. ResizeObserver dan requestAnimationFrame membatasi pembaruan virtual list. Reset scroll memakai key pencarian/sorting/halaman yang sudah diterima, bukan perubahan array track. Pembaruan metadata/favorit/download dan pengayaan Explore mempertahankan posisi; pengembalian fokus overlay memakai preventScroll. Navigasi keyboard meliputi Arrow/Home/End/PageUp/PageDown dan fokus dipulihkan setelah overlay ditutup. Submenu playlist menyesuaikan posisi viewport dan menyediakan pencarian serta checkbox. Hover hanya membuka submenu melalui mouse pada lebar mulai 640 px; layar lebih sempit dan sentuhan memakai klik atau keyboard agar submenu tidak menutupi aksi lain tanpa diminta. Drawer bersama menangani fokus modal, Esc, klik backdrop dan indikator swipe turun mobile. Mobile memakai bottom sheet (<768 px), desktop memakai panel samping; overlay dimulai 44 px di bawah title bar. Animasi mengikuti prefers-reduced-motion. Queue memakai tombol clear ikon saja serta pencarian debounce 100 ms yang memproses 500 track per batch sambil melepas event loop, dengan AbortController untuk membuang hasil lama. Hasil menyimpan indeks asli agar remove/context menu tetap benar setelah filter, termasuk duplikat. Reorder hanya tersedia tanpa filter.

Title bar menggantikan dekorasi Windows. Menu nama Resonance menyediakan mini/full player; API window Tauri menangani minimize/maximize/close dengan capability eksplisit. CloseRequested menangani tombol custom maupun Alt+F4 sesuai preferensi tray/quit; Quit pada tray selalu keluar. Media shortcuts dan notifikasi tetap ditangani native. Minimum full 320 x 480 dan mini 320 x 260.

## IPC dan pengujian

- Katalog: `library_query`, `library_tracks`, `library_action`, `library_cover`, `available_audio_ids`, `track_batch`.
- Migrasi: `library_migration`, `library_import`, `library_migrate_asset`, `library_migrate_playlist`.
- Playlist: `playlist_catalogue`, `playlist_mutate`, `playlist_memberships_many`.
- Online: `search_online`, `online_metadata`, `resolve_stream`, `prepare_stream`, `cancel_prepared_stream`, `consume_prepared_stream`, `online_status`, `download_track`, `cancel_download`, `configure_audio_cache`, `audio_cache_status`, `clear_audio_cache`.
- Desktop: `desktop_status`, `toggle_mini_player`, `set_close_behavior`, `notify_track`.

Event download-progress berisi jobId/percent/stage dan media-control membawa action. Model IPC memakai camelCase. Endpoint scanner, tag writer dan audio Rodio lama tidak lagi didaftarkan.

Vitest menguji stores/komponen/IPC dan race/stale results. Playwright menjalankan aplikasi Svelte dengan fixture IPC serta HTMLAudioElement nyata. Rust menguji SQLite/filesystem, publikasi/hash/migrasi/cache, proxy dan subprocess fixture. Katalog 100.000 track diuji pada native dan browser. Tes jaringan bersifat opt-in; CI Windows menjalankan suite deterministik, Java bundled, formatting/lint serta packaging. Cargo.lock dan package-lock.json dilacak untuk reproduksibilitas.

Check, build dan server Playwright memakai snapshot sumber terpisah di `.svelte-kit/verification/`, dengan generated files serta cache optimizer Vite sendiri. Port browser 1422 terpisah dari dev 1420 dan tidak memakai ulang server pengguna. Watcher dev mengabaikan workspace pemeriksaan, build dan hasil tes. Ini mencegah sync/build SvelteKit menulis ulang generated client yang sedang dipantau dev dan memicu full reload. Adapter native dan paket ikon di-prebundle sebelum route pertama agar discovery dependensi tidak memicu reload startup. Build sukses dipublikasikan ke `build/`; workspace temporer dibersihkan, termasuk sisa proses mati pada eksekusi berikutnya.

Antrean download dipersistenkan sebagai delta record per job di IndexedDB v2 sebelum transfer native dimulai. Snapshot v1 hanya dibaca saat migrasi skema. Pemulihan menyaring sumber/ID tidak valid dan menghapus path serta URL sementara. Job aktif menjadi `interrupted`, cancellation yang belum selesai menjadi `cancelled`. Resume memulai transfer baru dari awal dengan batas dua bersamaan. Rekonsiliasi membaca availability dari katalog dan menandai job selesai yang aset atau baris katalognya hilang sebagai gagal, dengan Retry pada ID job yang sama. Riwayat terminal dipangkas bertahap dari lebih dari 200 menjadi 100. Job interrupted tetap dipertahankan.

## Undo perubahan manual

Menu Resonance menyediakan Undo dengan nama aksi terakhir. Riwayat dibatasi 50 langkah/24 jam. Perintah katalog (Collections, favorit, metadata, playlist, download dan clear cache) membuka konteks pencatatan hanya di dalam transaksi writer SQLite. Registry tabel/kolom pada `history.rs` menghasilkan inverse SQL untuk baris yang berubah; nilai teks memakai literal hex agar Unicode, tanda kutip dan NUL tidak terpotong. Rollback tidak menyisakan event. Undo wajib LIFO, menonaktifkan pencatatan ulang, menaikkan generation dan memakai deferred foreign keys agar relasi playlist pulih atomik. Recent, playback dan pengayaan otomatis tidak dicatat.

Startup memasang schema dan trigger Undo dalam satu transaksi sebelum membaca intent pemulihan. Migrasi schema 4 memeriksa kolom `undo_attempts`: tabel lama yang hanya berisi `id` mendapat kolom `moves` dengan nilai awal `[]`, tanpa menghapus katalog, riwayat atau aset. Intent lama mempertahankan journal untuk percobaan Undo berikutnya; karena rencana pemindahan file belum direkam, startup tidak menebak file mana yang harus dipindahkan kembali. Rencana yang sudah tersedia dipertahankan. Kegagalan instalasi membatalkan perubahan schema dan penanda versi bersama; pembukaan berikutnya aman untuk mencoba kembali.

Aset yang dihapus secara eksplisit dipindah ke `undo/<event UUID>/<source key>` melalui cleanup yang dapat diulang. Undo mengembalikan audio/cover byte asli dan menyusun ulang manifest; cleanup otomatis tiap 15 detik membuang penampungan setelah event keluar dari batas/umur. File yang terkunci Windows tetap dapat ditunda. LRU otomatis tidak memakai penampungan ini. Ukuran cache/download yang ditampilkan hanya aset aktif, bukan penampungan Undo.

Perubahan queue, rencana download dan preferensi memakai command callback selama sesi; snapshot array immutable dibatasi 50, tanpa serialisasi katalog penuh. Undo transfer aktif membatalkan pekerjaan dan memulihkan rencana sebagai interrupted untuk Resume eksplisit. Play/Next/seek/volume tidak menjadi langkah Undo. Setelah Undo native, frontend menghidrasi hanya view yang sudah dimuat dalam batch 200 dan mempertahankan ID entry/scroll, bukan memuat seluruh katalog.

Fitur baru yang mengubah data harus memasukkan tabel/kolom ke registry, membuka satu konteks transaksi pada aksi manual, dan menyertakan tes inverse beserta relasi/asetnya. Perubahan state sesi mendaftarkan command melalui UndoStore; operasi otomatis tetap di luar konteks. Ini membuat efek samping dan batas pemulihan eksplisit tanpa menyalin seluruh database pada setiap klik.

Pilihan banyak lagu menggunakan Ctrl/Meta untuk toggle, Shift untuk rentang dan tekan lama 500 ms pada sentuhan; gerakan lebih dari 10 px membatalkan tekan lama agar scroll tetap alami. Pilihan terikat halaman hasil (maksimal 200 track untuk katalog), bertahan terhadap pengayaan metadata, dan direset saat pencarian/filter/pagination berubah. Toolbar menyediakan download, Collections, playlist, queue next/last, penghapusan download dan penghapusan Collections dengan penjelasan dampak.

`track_batch` memvalidasi seluruh input, memproses setiap ID YouTube sekali dalam satu transaksi tulis, dan mencatat satu aksi Undo. Membuat playlist beserta anggotanya juga satu transaksi. Pemilih playlist memakai jalur ini untuk satu lagu maupun pilihan banyak lagu. Pemilih membaca keanggotaan dalam batch maksimal 200 ID pada satu snapshot SQLite per batch, lalu menampilkan centang untuk playlist yang memuat seluruh pilihan. Hasil hanya disimpan selama menu terbuka. Pembacaan ringkasan dan mutasi atribut playlist diurutkan di store agar hasil startup yang terlambat tidak menimpa perubahan pengguna. Download kelompok menyimpan ID event Undo pada job IndexedDB; publikasi audio asinkron bergabung ke event tersebut. Undo membatalkan job terkait, menunggu transfer berhenti, lalu membalik katalog/aset. Publikasi yang terlambat ditolak setelah event di-Undo atau kedaluwarsa. Queue memakai satu snapshot Undo untuk setiap penyisipan kelompok.

Penghapusan satu lagu maupun kelompok memakai jalur `track_batch` yang sama untuk menghapus download atau keanggotaan Collections. Jalur ini memblokir enqueue ulang sumber yang dipilih, membatalkan rencana menunggu/aktif dan menunggu transfer berhenti sebelum mutasi katalog. Sumber lain tetap berjalan. Job yang dibatalkan menyimpan referensi event Undo di IndexedDB selama 24 jam; Undo katalog mengembalikan rencana sebagai interrupted tanpa memulai transfer otomatis. Retensi memakai indeks dan satu timer per kelompok, sehingga kedaluwarsa tetap berjalan ketika aplikasi terus terbuka tanpa menelusuri seluruh antrean. Kegagalan mutasi juga meninggalkan rencana yang bisa di-Resume; kegagalan inisialisasi IndexedDB tidak menjalankan penghapusan native dan bisa dicoba ulang pada sesi yang sama. Handler native membatalkan transfer sumber setelah memvalidasi seluruh pilihan; generation tetap melindungi publikasi terlambat.

## Backup katalog dan pemeriksaan konsistensi

Settings mengekspor format JSON `resonance-catalogue` versi 2 dengan Collections, favorit, metadata asli/edit pribadi, waktu penambahan serta playlist (ID/nama/pin/cover/urutan ID sumber). Audio, path privat, URL stream, riwayat pemutaran dan cache tidak disertakan. Ekspor memakai snapshot SQLite yang konsisten dan temporary file/sync/rename; file tujuan harus di luar penyimpanan internal aplikasi.

Impor memvalidasi format/versi, ID sumber, duplikat, referensi playlist, metadata dan cover sebelum menulis. Batas file 512 MiB. Satu transaksi menggabungkan menurut ID YouTube/playlist, mengganti metadata dan playlist yang bertabrakan menurut backup, mempertahankan entri lain serta aset pada perangkat. Edit pribadi tetap dilindungi dari enrichment berikutnya. Seluruh impor menjadi satu perintah Undo. JSON diproses pada blocking pool; frontend hanya menerima jumlah hasil dan menghidrasi view yang sedang dimuat.

Check storage menghitung SHA-256 audio dengan buffer 64 KiB, mencocokkan ukuran, database aset, manifest, sidecar dan folder sumber kanonis. Repair menyusun ulang manifest yang hilang/berbeda, menghilangkan referensi cover hilang, memulihkan orphan manifest valid milik track yang belum dihapus, serta mencabut availability aset hilang/rusak tanpa menghapus Collections/favorit/playlist. ID/hash/ekstensi/nama cover divalidasi; symlink dan direktori bukan milik sumber tidak dipulihkan. Staging tidak diteruskan sebagai byte parsial. File/folder belum lengkap dilaporkan; tidak dihapus saat mungkin ada transfer aktif. Perubahan baris repair masuk Undo, sementara manifest turunan dibangun ulang dari baris aset yang dipulihkan. Manifest aset yang ditolak dilepas agar publikasi berikutnya tidak mengadopsi referensi rusak; transfer baru yang terverifikasi dapat mengganti byte rusak berukuran sama di path SHA semula.

Audit memakai keyset pagination 32 aset dan melepaskan koneksi pembacaan sebelum hashing 64 KiB. Tidak ada mutex aset atau transaksi SQLite selama pemeriksaan file. Progress dan Cancel menggunakan jobId, satu audit aktif per instance. Event progress ke WebView digabungkan maksimal sekitar 10 kali per detik; status selesai/cancel dikirim segera agar ribuan file kecil tidak membanjiri UI. Repair mengambil mutex dan writer hanya untuk batch maksimal 32, lalu memvalidasi ulang generasi, JSON aset, ukuran dan waktu file. Aset yang berubah atau writer sibuk dilewati untuk audit berikutnya. Cancel membatalkan batch yang belum commit; batch selesai tetap berlaku dan bisa di-Undo per batch. Manifest merupakan data turunan; perubahan filesystem sebelum transaksi terputus diperiksa kembali pada audit berikutnya.

Persistensi download v2 menyimpan satu record IndexedDB per job dan urutan stabil. Inisialisasi single-flight yang gagal dapat dicoba ulang dalam sesi yang sama; pembacaan berhasil tidak diulang hanya karena rekonsiliasi gagal, dan perubahan lokal yang belum tersimpan dipertahankan. State memakai indeks jobId reaktif, urutan ID stabil, serta indeks waiting/history dan penghitung aktif/interrupted. Progress hanya mengganti record terkait tanpa menelusuri atau merender ulang seluruh antrean. Resume memproses 100 job per batch dan memberi giliran event loop. Retensi memangkas riwayat terminal dari lebih dari 200 menjadi 100 per batch; job interrupted tidak dipangkas atau dihapus oleh Clear history. Upgrade dari v1 memigrasikan hanya snapshot yang sudah dipublikasikan dalam satu transaksi versionchange; chunk hilang membatalkan upgrade dan mempertahankan database lama. Perubahan stage/antrean ditulis segera, progress digabungkan setiap 200 ms untuk UI dan maksimal sekali per detik ke disk. Transaksi delta memakai durability strict; perubahan yang gagal disimpan tetap ditandai untuk dicoba ulang. Retry dan Resume menggunakan jobId semula. Jika penyimpanan job awal gagal (misalnya quota penuh), transfer tidak dimulai; baris menjadi interrupted dan dapat di-Resume setelah storage pulih tanpa kehilangan perubahan yang belum tersimpan.

Storage usage dihitung pada worker melalui satu pengukuran gabungan: ukuran audio cache/download yang benar-benar ada, Undo, staging, database/WAL, total aset dan ruang disk. Versi SQLite sebelum/sesudah dan pemeriksaan mutex aset tanpa menunggu mendeteksi mutasi saat walk; hasil bertanda tidak konsisten dijadwalkan ulang. Refresh yang datang saat pembacaan berlangsung selalu menghasilkan pembacaan susulan, termasuk pada batas penyelesaian Promise. Cache/download dan total filesystem tidak lagi diterbitkan dari dua IPC terpisah. Settings menampilkan seluruh kategori dan peringatan ruang rendah, memakai satuan adaptif agar file staging kecil tidak dibulatkan menjadi nol. UI menyediakan refresh manual; angka adalah ukuran file logis, bukan alokasi blok disk, dan dapat berubah selama transfer. fs2 membaca ruang tersedia/total volume; kegagalan pembacaan ditampilkan sebagai tidak tersedia.

Download/cache melakukan preflight dengan cadangan 256 MiB serta kebutuhan staging+salinan publikasi, memeriksa ulang tiap 8 MiB transfer dan sebelum publikasi. Penolakan ruang rendah atau error I/O tidak memublikasikan availability. Ini headroom, bukan reservasi eksklusif terhadap proses lain di OS; kegagalan disk tetap ditangani sebagai kegagalan job yang dapat di-Retry.

Quarantine audio Undo dibatasi 1 GiB global, 50 langkah, dan 24 jam. Indeks pemilik direktori dimuat sekali per cleanup pass; audio tertua dilepas sebelum aset baru dipindahkan. Aset yang melebihi batas tidak ditahan. Journal katalog tetap tersedia, sehingga Undo memulihkan relasi/metadata tetapi tidak mengklaim offline jika audio sudah dilepas. File terkunci tetap dihitung; penghapusan dicoba ulang pada maintenance.

Undo merekam intent beserta rencana file yang sebelumnya tidak ada di direktori aktif dalam transaksi terpisah sebelum pemindahan. Startup memulihkan intent yang belum commit sebelum cleanup; file yang sejak awal sudah ada tidak dipindahkan kembali. Commit invers katalog sekaligus menghapus intent. Kegagalan runtime juga mencoba mengembalikan file agar Undo bisa diulang. Hook crash dan disk fault hanya aktif pada feature test-tools; tes menggunakan child process miliknya sendiri. Pengujian forced termination mencakup sesudah audio/manifest publikasi, sebelum commit impor, serta sebelum/sesudah commit Undo. SQLITE_FULL diuji melalui max_page_count; ENOSPC/ruang rendah diinjeksikan tanpa memenuhi disk pengguna.

Benchmark opt-in memakai fixture katalog 100.000 track untuk mengukur startup, query, mutasi favorit, dan memori native. Skenario browser dan pengukuran aplikasi terpasang dicatat di [PROJECT_SPEC.md](PROJECT_SPEC.md).

State navigasi menyimpan search, filter, pagination, sorting key dan scroll per halaman (maksimal 100 view dalam sessionStorage, tanpa baris katalog/audio). Back dan perpindahan tab memulihkan scroller utama setelah hasil IPC/daftar virtual siap; input scroll pengguna membatalkan pemulihan. Perubahan filter/sorting tetap kembali ke halaman pertama.

Konektivitas membedakan sinyal perangkat offline dari kegagalan sumber yang diamati melalui request search/resolve/download. Sukses cache tidak mengubah status YouTube. Download menunggu koneksi pada jobId yang sama, melepaskan slot transfer saat menunggu, serta retry jaringan maksimal 3 kali dengan jeda 2/8/30 detik. Private/deleted/restricted/tools memerlukan retry manual. Pembatalan dan Undo menghapus rencana retry; antrean yang dipulihkan tetap membutuhkan Resume eksplisit.

Backup otomatis memakai ekspor katalog portable di worker saat startup dan pemeriksaan per jam, maksimal sekali tiap 24 jam, dengan retensi 7 salinan. Sebelum restore dibuat 3 salinan bergilir. Sebelum perubahan schema, `VACUUM INTO` membuat snapshot SQLite konsisten termasuk WAL yang sudah commit, dipublikasikan atomik setelah sync; 3 snapshot dipertahankan. Pada setiap rotasi, salinan yang baru diterbitkan mendapat satu tempat dalam batas retensi, termasuk ketika jam sistem mundur. Migrasi dibatalkan jika snapshot gagal. Snapshot database untuk pemulihan administratif tidak ditawarkan sebagai impor JSON. Semua backup di `music-library/data/backups`, tanpa audio. Ekspor manual tetap diperlukan untuk salinan di perangkat lain. Pratinjau restore memvalidasi dokumen dan menghitung Collections, playlist, favorit, edit metadata serta lagu baru/diperbarui. Satu kueri SQLite memeriksa semua ID yang akan diimpor terhadap keanggotaan Collections pada saat kueri berjalan. Konfirmasi membawa SHA-256 dokumen yang diperiksa; perubahan file ditolak. Impor tetap merge transaksional satu Undo dan mempertahankan audio lokal.

Diagnostik menyimpan ring buffer maksimal 256 operasi native: provider, operasi, timestamp, durasi dan kategori hasil. Search kedua katalog, resolve beserta probe CDN, dan metadata Music diukur; future yang kalah race dicatat cancelled, bukan kegagalan. Raw stderr, query, judul, ID sumber, path dan URL tidak disimpan dalam event. Export dari Settings menambahkan versi aplikasi, versi bundel terpin dan hasil pemeriksaan versi komponen aktual; error versi hanya kategori. Berkas JSON dipublikasikan atomik di luar penyimpanan musik.


Updater native menyimpan satu offer yang sudah diperiksa, dikunci ID acak dan guard operasi tunggal. Kanal HTTPS dibundel di `src-tauri/update-channel.json`; kunci publik berasal dari konfigurasi build Tauri, bukan Settings atau manifest jaringan. `requireSignedVersion` mengikat versi manifest pada trusted comment Minisign. Download maksimum 512 MiB dan timeout 600 detik, redirect terbatas HTTPS, ruang bebas diperiksa, backup before-update disimpan sebelum installer, lalu plugin memverifikasi signature saat download dan instalasi. Pratinjau tidak memasang paket. Rollback memakai endpoint previous.json dan comparator lebih lama hanya saat diminta pengguna. Update memuat seluruh aplikasi dan extractor yang dipin; tidak menjalankan kode extractor arbitrer dari respons jaringan. Retensi before-update 3 snapshot portable, terpisah dari 7 daily, 3 before-restore dan 3 pre-migration. UI tanpa kunci publik tetap nonaktif; aktivasi produksi membutuhkan secret maintainer dan aset rilis bertanda tangan. Release helper menolak manifest yang signature-nya tidak menyebut versi yang sama; verifikasi kriptografi tetap dilakukan native sebelum pemasangan.
