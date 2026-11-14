# Arsitektur Resonance

Implementasi desktop sampai Phase 3 berfokus pada YouTube dan YouTube Music. [PROJECT_SPEC.md](PROJECT_SPEC.md) menjadi sumber cakupan/verifikasi; [README](../README.md) menjelaskan penggunaan dan build.

## Komponen

```mermaid
flowchart LR
  UI[Svelte UI] --> Stores[Library / Playlist / Queue / Player]
  Stores --> IPC[Tauri commands]
  IPC --> DB[SQLite WAL + FTS5]
  IPC --> Online[yt-dlp / NewPipe race]
  IPC --> Music[YouTube Music metadata]
  Online --> YouTube[YouTube audio CDN]
  YouTube --> Proxy[Loopback proxy]
  Proxy --> Audio[HTMLAudioElement]
  Proxy --> Assets[Immutable shared asset store]
  IPC --> Assets
  Assets --> Proxy
  IPC --> Desktop[Title bar / Tray / Media keys / Mini player]
```

Rodio, scanner folder, pemutaran path eksternal dan penulisan tag audio dihapus. HTMLAudioElement memutar sumber online maupun aset internal melalui proxy yang sama. Lofty hanya digunakan untuk validasi gambar dan membaca cover download lama saat migrasi, tidak menulis audio.

## Identitas dan database

Track memakai `id = youtube:<video ID>` serta `youtubeId` yang peka kapitalisasi. `source` tetap youtube meskipun `filePath` tersedia. Collections menjadi induk koleksi: Favorite, penambahan ke playlist, dan Download otomatis menambahkan keanggotaan Collections. Unfavorite atau penghapusan dari playlist mempertahankan Collections. Streaming, queue, cache playback dan riwayat tidak menambahkan Collections. Edit metadata pribadi memerlukan keanggotaan Collections dan divalidasi dalam transaksi native sebelum penulisan apa pun.

Track memisahkan `rawTitle` (judul sumber, tidak tampil dan tidak dapat diedit) dari `title` (judul musik yang dapat diedit). Judul sumber memakai judul metadata YouTube Music jika tersedia, termasuk field `track` extractor; jika tidak tersedia, judul video menjadi nilai awal keduanya. `artist` hanya berasal dari metadata artis, tidak dari uploader/channel; nilai kosong ditampilkan sebagai Unknown Artist. Uploader tidak disimpan. `musicMetadata` menandai hasil lookup Music dengan video ID yang sama, sehingga snapshot pencarian lama tidak menurunkan kualitas metadata. Lookup Music dapat memperbarui judul sumber sambil mempertahankan edit pribadi. Native hanya menerima field katalog yang dapat diedit pada aksi metadata; judul sumber dan data teknis dipertahankan dari database.

Migrasi schema 3 menginisialisasi judul sumber dari judul lama dan mengosongkan artist pada track lama tanpa edit pribadi karena asal artist/uploader tidak dapat dibedakan. Artist pada track yang pernah diedit di katalog native dipertahankan agar edit pribadi tidak hilang. FTS diperbarui dalam transaksi yang sama, tanpa mengubah audio, membership, favorit, atau playlist. Impor snapshot legacy dan pemulihan sesi juga tidak mempercayai artist tanpa identitas metadata baru. Jika judul lama sudah diedit, judul sumber aslinya tidak dapat direkonstruksi; lookup Music berikutnya menggantikannya saat lagu ditemukan atau diputar.

Database `music-library/data/local.db` memakai SQLite WAL, foreign keys, busy timeout, transaksi dan prepared statements. Tabel tracks menyimpan snapshot metadata serta kolom terindeks untuk membership/sort. FTS5 unicode61 mengindeks judul/artis/album; input pencarian diubah menjadi token prefix yang dikutip, bukan SQL/FTS mentah. Relasi playlist menyimpan ID video dan posisi, sehingga edit metadata berlaku pada semua playlist. Katalog playlist hanya mengirim ringkasan jumlah/durasi/artwork, bukan seluruh track.

Operasi sinkron database/hash/filesystem dipanggil melalui `spawn_blocking`. Query track dibatasi 200 item dan import 250 item per IPC; migrasi frontend memakai batch 200. Collections/Favorites/detail playlist memakai paging dan virtualisasi. Cache frontend untuk status track dibatasi 2.000 item, riwayat 100, cover 128 item/8 MiB dengan empat pembacaan bersamaan. Request revision mencegah query lama mengganti hasil baru. Halaman sebelumnya tetap tampil selama query berikutnya.

Artwork di daftar track, playlist, queue dan semua mode player memakai komponen yang sama. Urutannya adalah sidecar lokal jika tersedia, cover metadata YouTube Music, lalu thumbnail video dengan ID yang sama jika cover gagal dimuat. Jika semua sumber gagal (termasuk byte gambar rusak), ikon placeholder menggantikan elemen gambar. Setiap URL dicoba sekali per set sumber; perubahan judul/status tidak mengulang URL gagal, sedangkan perubahan sumber/track mengizinkan percobaan baru. Gambar remote tidak mengirim Referer dan decoding berjalan asinkron; daftar tetap memakai lazy loading.

Play/queue seluruh playlist merupakan aksi eksplisit: frontend mengambil beberapa halaman dengan yield antarbatch, lalu memasukkan satu batch ke queue agar Queue Next/Last mempertahankan urutan. Ini tetap membutuhkan memori sesuai panjang queue yang diminta pengguna.

## Penyimpanan aset

Root memakai `app_local_data_dir()/music-library`. Direktori sumber adalah `downloads/youtube/<dua karakter hash>/<SHA-256 ID video>`; hash ID mempertahankan perbedaan kapitalisasi di filesystem Windows. Nama file audio adalah SHA-256 byte audio ditambah ekstensi sumber. Satu direktori sumber menyimpan satu audio, `manifest.json`, serta cover JPEG/PNG jika tersedia.

Manifest mencatat video ID, digest, ekstensi, content type, ukuran, pin download dan nama cover. Metadata lagu berada di database. Audio tidak ditranscode, diubah tag-nya atau diinject cover. Format MP3/FLAC/WAV lama dapat dimigrasikan sebagai byte asli, sedangkan download baru menggunakan format stream sumber. Download tidak menawarkan folder atau format pilihan.

Publikasi menghitung SHA dengan buffer 64 KiB, mengambil mutex aset, memeriksa generation sumber, lalu menulis temporary file/sync sebelum publikasi audio dan manifest. Database aset diperbarui setelah manifest. Jika proses berhenti di antara manifest dan commit database, publikasi berikutnya dapat memulihkan manifest valid. Aset yang terpotong tidak digunakan ulang; publikasi memperbaikinya. Tidak ada klaim transaksi atomik lintas SQLite dan filesystem.

Mutex per video menyatukan download bersamaan. Cache dan download memakai objek sama; promosi mengubah status pin tanpa menyalin atau memodifikasi audio. Aset lengkap diverifikasi ukuran sebelum digunakan ulang. File sementara download berada di staging; file staging lama dibersihkan setelah restart. File yang tidak lagi direferensikan oleh publikasi di direktori sumber dibersihkan setelah commit.

## Cache dan penghapusan

Cache memiliki dua batas yang berlaku bersamaan: 500 track dan 5 GB (1024³ byte) secara default; masing-masing 0 menonaktifkan batas tersebut. LRU menghapus aset tanpa pin sampai kedua batas terpenuhi. Audio tunggal yang melebihi batas ukuran tidak dicache. Settings memisahkan jumlah/ukuran byte audio cache dan download offline. `delete_download` membatalkan transfer sumber, menaikkan generation dan menghapus aset/cover tanpa mengubah Collections, favorit, playlist atau riwayat; publikasi lama tidak dapat mengembalikan download tersebut.

Settings menyediakan `clear_audio_cache` untuk menghapus seluruh aset tanpa pin, tanpa mengubah preferensi cache, keanggotaan Collections atau download offline. Clear dan publikasi transfer diserialisasi dengan generation guard bersama; transfer yang dimulai sebelum clear tidak dapat mengisi ulang cache. I/O tetap berjalan pada blocking pool. Frontend mengantrekan clear bersama konfigurasi cache, menggabungkan klik berulang, menampilkan progress dan memperbolehkan retry setelah toast error.

Proxy dapat menyimpan transfer playback lengkap yang sama sambil mengirim chunk ke player, tanpa buffering seluruh audio. Hanya transfer lengkap dengan ukuran yang sesuai dipublikasikan. Respons parsial tidak menjadi cache lengkap. LRU hanya menghapus aset tanpa pin; menonaktifkan cache menghapus cache biasa tetapi mempertahankan download eksplisit. Status cache menghitung aset tanpa pin; ukuran download menghitung audio dengan pin secara terpisah, tanpa menghitung byte objek yang sama dua kali. Ukuran ini tidak termasuk cover, manifest dan database.

Remove from library membatalkan job download sumber tersebut, mengosongkan membership dan status favorit, menghapus relasi dari semua playlist, menaikkan generation dan menghapus referensi aset dalam transaksi. Indeks youtube_id pada relasi playlist membatasi pencarian relasi yang harus dihapus. Direktori audio/cover/manifest masuk antrean cleanup. Transfer yang dimulai sebelum remove gagal saat publikasi karena generation berbeda, termasuk jika lagu segera ditambahkan kembali. Persiapan job yang sudah dibatalkan tidak boleh menghidupkan kembali membership.

Cleanup hanya menerima path direktori sumber terkelola. File Windows yang sedang dipakai dapat tertunda; maintenance mencoba lagi setiap 15 detik dan sebelum publikasi sumber tersebut. Publikasi baru ditahan sampai cleanup lama selesai. Riwayat tetap ada dan dapat kembali memakai stream. File eksternal pengguna tidak menjadi target cleanup.

## Migrasi

Upgrade skema SQLite ke versi 2 berjalan sekali dalam transaksi: favorit, isi playlist, dan download eksplisit lama yang belum menjadi anggota dimasukkan ke Collections tanpa menghapus referensi pengguna. Trigger Favorite dan penambahan relasi playlist menegakkan keanggotaan yang sama untuk mutasi biasa maupun import lama. Marker versi mencegah startup berikutnya memulihkan lagu yang sudah dihapus pengguna.

`library_migration` lebih dahulu memindahkan cache aplikasi lama jika ada, kemudian memeriksa marker migrasi. Index cache rusak dipertahankan dan tidak menghalangi migrasi katalog. Cache yang sukses dipindahkan dibersihkan dari lokasi cache lama dan mengikuti limit cache baru.

Frontend membaca data v1 di localStorage serta snapshot IndexedDB. ID YouTube eksplisit dipertahankan; file download lama tanpa ID hanya dikenali jika namanya tepat berupa video ID dan berada langsung di folder download lama yang dikenal. File lokal lain dikecualikan. Track dideduplikasi sebelum import, flags digabungkan, riwayat dan relasi playlist dipertahankan. Pengumpulan dan import besar memberi yield ke UI.

Download lama disalin ke aset internal, termasuk cover tertanam yang dapat dibaca, tanpa menulis atau menghapus file asal. Playlist dimigrasikan maksimal 200 track per panggilan dan mempertahankan urutan. Marker selesai ditulis setelah semua tahap berhasil. Import dan batch relasi aman diulang; data v1 tetap ada sebagai cadangan. Jika migrasi gagal, katalog yang sudah tersimpan tetap dapat dibuka dan kegagalan ditampilkan melalui toast; startup berikutnya mencoba lagi.

## Integrasi online

Pencarian selalu mencakup YouTube Music dan YouTube, Music lebih dahulu, exact-ID dedup dan hasil parsial ketika satu katalog gagal. Adapter search memiliki fallback yt-dlp ke NewPipe. Resolusi playback/download berlomba melalui kedua extractor termasuk probe stream; hasil valid pertama dipakai dan future/proses lain dibatalkan. Tidak ada API resmi, API key atau konfigurasi provider.

Metadata menggunakan endpoint anonim Music WEB_REMIX, lalu extractor Music dan bridge NewPipe. Hanya video ID yang sama diterima. Cache metadata 128 lagu/15 menit; respons HTTP maksimum 4 MiB dan timeout 12 detik. Explore memperkaya hasil dengan maksimal tiga lookup bersamaan. Edit metadata katalog dilindungi dari overwrite hasil remote berikutnya.

Subprocess memakai path resource absolut, tanpa shell/config/plugin pengguna. yt-dlp memakai Deno bawaan; NewPipe memakai JRE bawaan dengan heap maksimum 128 MiB. Bridge memakai classpath relatif terhadap resource untuk menghindari ClassNotFoundException pada canonical Windows path. Build mengunci versi/checksum, memverifikasi unduhan dan menyertakan notices/source bridge.

Downloads (`/downloads`) mengelola antrean persisten bersama dengan dua transfer aktif, deduplikasi YouTube ID, pembatalan dan retry. Download playlist memakai pagination katalog dan melepas event loop saat menambah antrean. Riwayat selesai dibatasi 100 job; daftar divirtualisasi. Native mengakui registrasi job sebelum resolve sehingga cancel yang berlomba dengan registrasi dapat diulang, membatasi update progress 200 ms dan menghentikan koneksi tanpa data setelah 30 detik. Menghapus download tetap mempertahankan Collections.

Download dibatasi dua job dan diserialisasi per video, memakai staging, progress serta pembatalan. Cache lengkap dipromosikan langsung; bila tidak ada, audio dari CDN disimpan dalam encoding sumber. Cover dibatasi 5 MiB/12 detik dengan host/redirect allowlist. Kegagalan cover mempertahankan audio yang sukses.

Proxy bind 127.0.0.1 dengan port acak dan token UUID. Upstream harus HTTPS googlevideo.com, redirect maksimum tiga dan header extractor yang diizinkan. Registry dibatasi delapan token/enam jam. Signed URL tidak disimpan sebagai identitas track. File internal mendukung HTTP range/416 untuk seek offline. Jika stream gagal, player mencoba provider alternatif dan memulihkan posisi; retry dibatasi.

## UI, playback dan desktop

Home (`/`) menyiapkan ruang rekomendasi. Collections (`/collections`) adalah katalog tersimpan yang sebelumnya bernama Library. Library (`/library`) menjadi hub Recents, Collections, Favorites, Playlists dan Downloads. Downloads juga dapat dibuka melalui sidebar dan ringkasan download Explore. Navigasi utama Home/Explore/Library/Settings dibagi melalui `navigation.ts` antara sidebar/rail desktop dan bottom bar mobile (<768 px). Semua kategori dan detail playlist mempertahankan status aktif Library. Player berada di atas bottom bar; expanded/mini player menyembunyikannya.

Player bar di bawah 768 px memakai mode ringkas; Favorite tersedia mulai 375 px. Tablet mulai 768 px memakai grid desktop dengan kolom kiri/kanan simetris agar playback berada di tengah, tanpa panel expanded. Badge status pasif 10 px berada di kanan atas judul, tetap utuh setelah elipsis; Favorite mengikuti informasi lagu. Pada mobile, ketukan informasi lagu atau swipe naik dari seluruh player bar membuka panel penuh yang dimulai dari atas dan bisa di-scroll: header Now Playing/menu aksi, cover, judul dengan Favorite/queue berdampingan, seekbar, lalu playback. Expanded player tidak memiliki volume; Settings mengontrol `player.volume` yang sama dengan bar dan checkpoint sesi. Menu aksi track dibagi dengan TrackTable agar aturan Collections/offline konsisten. State panel memakai shallow history SvelteKit: Back menutup, Forward membuka kembali, route/playback tetap berjalan. Panel memerangkap fokus, membuat latar inert dan memulihkan fokus. Swipe turun menutup hanya jika dimulai saat panel berada di atas; selain itu scroll native tetap berfungsi. Slider, gerakan horizontal dan gesture dibatalkan tidak mengubah panel; swipe pada tombol tidak memicu klik tambahan. Queue drawer berada di atas expanded player tanpa mengubah shallow history panel; selama drawer terbuka player menjadi inert. Menutup drawer dengan klik luar, Esc atau drag turun mengembalikan expanded player dan fokus tombol queue. Resize ke 768 px menutup panel. Mode mini desktop tetap terpisah. Slider volume bar maksimal 128 px; Settings menyediakan slider tersendiri. Bar tablet/desktop dan mini player menempatkan tombol Track actions (`...`) tepat di kanan queue, memakai menu aksi lagu yang sama. Tombol dinonaktifkan tanpa lagu terpilih; kolom opsi dapat menyusut tanpa menggeser pusat playback. Pada compact mobile tombol ini tersembunyi bersama opsi volume/queue; expanded tetap memakai tombol di header.

Kegagalan sumber diklasifikasikan konservatif: private, dihapus, pembatasan, koneksi, tools, atau tidak diketahui. Resolve hanya mengulang sekali untuk koneksi sementara; HTTP 403 generik tidak dianggap bukti private. Toast menyediakan Retry/Skip; entry gagal dikecualikan dari navigasi otomatis dan sumber permanen dari seluruh duplikat sampai retry manual atau queue baru.

Setiap kemunculan lagu di queue memiliki `queueEntryId` UUID terpisah dari ID YouTube. Navigasi, shuffle, history, remove, dan key virtual list memakai identitas kemunculan; pengayaan metadata tetap dibagikan berdasarkan sumber tanpa mengganti ID entry. Snapshot sesi mempertahankan ID tersebut; sesi lama diberi ID saat dipulihkan.

Filter Tersedia offline diterapkan di SQLite sebelum count/pagination untuk Collections, Favorites dan playlist; Recents memfilter snapshot terbaru. Saat navigator melaporkan offline, queue hanya memilih file cache/download yang benar-benar ada, tanpa memanggil metadata/extractor. `available_audio_ids` memeriksa file pada worker blocking. `resolve_stream` juga menolak akses jaringan jika `offlineOnly` aktif. Skip menampilkan toast info dan antrean tanpa audio tersedia berhenti, termasuk mode repeat. Play All memilih lagu pertama yang tersedia, atau lagu tersedia acak saat shuffle aktif. Filter Tersedia offline hanya menampilkan download eksplisit; queue juga dapat memakai cache lengkap yang masih ada.

Player membedakan loading awal, buffering, playing, paused, error dan idle. waiting/stalled mengaktifkan spinner Play/Pause tanpa mengubah posisi; pause tetap bisa digunakan saat buffering. Watchdog memeriksa kemajuan tiap detik: empat detik tanpa kemajuan menandai buffering, 15 detik memicu satu pemulihan sumber pada posisi terakhir. Sumber pengganti yang kembali macet menjadi error, tanpa loop retry; pause/stop/revisi sumber membatalkan kelanjutan yang sudah usang. Retry manual setelah error melanjutkan posisi terakhir; lagu yang selesai normal dimulai dari awal.

Dalam 20 detik terakhir playback aktif, satu kandidat berikutnya dipersiapkan. Peek shuffle tidak mengonsumsi pilihan; repeat-one memilih sumber sekarang, repeat-queue membungkus antrean. Perubahan urutan/isi queue, shuffle, repeat, pause, seek menjauh dari akhir, offline atau unmount membatalkan persiapan. Native memakai request ID dan watch cancellation untuk menghentikan resolver/probe/buffer, termasuk cancel sebelum registrasi. Buffer prefix maksimum 256 KiB, timeout 12 detik, masa simpan frontend 60 detik; tidak menulis cache atau meneruskan download spekulatif. Saat dikonsumsi, proxy memakai ulang prefix dan meminta range sisanya; cache penuh baru boleh dipublikasikan setelah playback dimulai. Kegagalan persiapan kembali ke resolve biasa.

Command player diserialisasi dan memakai generation guard. Sumber baru disiapkan dengan volume nol sebelum sumber sebelumnya dihentikan; kegagalan persiapan mempertahankan playback lama. Stop membatalkan load tertunda. Seek tetap tersedia setelah queue selesai. Error memakai toast; persiapan audio memakai spinner tombol Play.

Sesi playback memakai checkpoint localStorage berversi (lagu terpilih, posisi, volume, shuffle/repeat, status play dan maksimal 100 riwayat Previous). Posisi disimpan per interval lima detik serta sebelum unload/pagehide, saat visibility berubah, dan sebelum full reload Vite. Antrean disimpan terpisah secara asynchronous di IndexedDB dalam chunk 200 lagu dengan yield ke UI; publikasi revision dan pembersihan snapshot lama bersifat atomik. Penulisan diserialisasi dan perubahan tertunda digabungkan. Snapshot menyimpan ID YouTube dan metadata tampilan, tanpa path privat atau URL stream/proxy sementara. Startup menghidrasi lagu terpilih dari katalog native. Pemulihan yang terlambat tidak menimpa aksi pengguna. Reload melanjutkan sesi aktif dari posisi tersimpan; dokumen aplikasi baru memulihkan sesi paused tanpa resolusi stream sampai Play ditekan.

TrackTable memakai scroller halaman utama sehingga baris terakhir tidak tertutup player; QueueDrawer memakai scroller sendiri. ResizeObserver dan requestAnimationFrame membatasi pembaruan virtual list. Reset scroll memakai key pencarian/sorting/halaman yang sudah diterima, bukan perubahan array track. Pembaruan metadata/favorit/download dan pengayaan Explore mempertahankan posisi; pengembalian fokus overlay memakai preventScroll. Navigasi keyboard meliputi Arrow/Home/End/PageUp/PageDown dan fokus dipulihkan setelah overlay ditutup. Submenu playlist menyesuaikan posisi viewport dan menyediakan pencarian serta checkbox. Hover hanya membuka submenu melalui mouse pada lebar mulai 640 px; layar lebih sempit dan sentuhan memakai klik atau keyboard agar submenu tidak menutupi aksi lain tanpa diminta. Drawer bersama menangani fokus modal, Esc, klik backdrop dan indikator swipe turun mobile. Mobile memakai bottom sheet (<768 px), desktop memakai panel samping; overlay dimulai 44 px di bawah title bar. Animasi mengikuti prefers-reduced-motion. Queue memakai tombol clear ikon saja serta pencarian debounce 100 ms yang memproses 500 track per batch sambil melepas event loop, dengan AbortController untuk membuang hasil lama. Hasil menyimpan indeks asli agar remove/context menu tetap benar setelah filter, termasuk duplikat. Reorder hanya tersedia tanpa filter.

Title bar menggantikan dekorasi Windows. Menu nama Resonance menyediakan mini/full player; API window Tauri menangani minimize/maximize/close dengan capability eksplisit. CloseRequested menangani tombol custom maupun Alt+F4 sesuai preferensi tray/quit; Quit pada tray selalu keluar. Media shortcuts dan notifikasi tetap ditangani native. Minimum full 320 x 480 dan mini 320 x 260.

## IPC dan pengujian

- Katalog: `library_query`, `library_tracks`, `library_action`, `library_remove`, `library_cover`, `delete_download`, `available_audio_ids`.
- Migrasi: `library_migration`, `library_import`, `library_migrate_asset`, `library_migrate_playlist`.
- Playlist: `playlist_catalogue`, `playlist_mutate`, `playlist_memberships`.
- Online: `search_online`, `online_metadata`, `resolve_stream`, `prepare_stream`, `cancel_prepared_stream`, `consume_prepared_stream`, `online_status`, `download_track`, `cancel_download`, `configure_audio_cache`, `audio_cache_status`, `clear_audio_cache`.
- Desktop: `desktop_status`, `set_mini_player`, `set_close_behavior`, `hide_to_tray`, `notify_track`.

Event download-progress berisi jobId/percent/stage dan media-control membawa action. Model IPC memakai camelCase. Endpoint scanner, tag writer dan audio Rodio lama tidak lagi didaftarkan.

Vitest menguji stores/komponen/IPC dan race/stale results. Playwright menjalankan aplikasi Svelte dengan fixture IPC serta HTMLAudioElement nyata. Rust menguji SQLite/filesystem, publikasi/hash/migrasi/cache, proxy dan subprocess fixture. Katalog 100.000 track diuji pada native dan browser. Tes jaringan bersifat opt-in; CI Windows menjalankan suite deterministik, Java bundled, formatting/lint serta packaging. Cargo.lock dan package-lock.json dilacak untuk reproduksibilitas.

Check, build dan server Playwright memakai snapshot sumber terpisah di `.svelte-kit/verification/`, dengan generated files serta cache optimizer Vite sendiri. Port browser 1422 terpisah dari dev 1420 dan tidak memakai ulang server pengguna. Watcher dev mengabaikan workspace pemeriksaan, build dan hasil tes. Ini mencegah sync/build SvelteKit menulis ulang generated client yang sedang dipantau dev dan memicu full reload. Build sukses dipublikasikan ke `build/`; workspace temporer dibersihkan, termasuk sisa proses mati pada eksekusi berikutnya.

Antrean download dipersistenkan di IndexedDB dalam snapshot atomik berukuran 200 job per chunk, sebelum transfer native dimulai. Pemulihan menyaring sumber/ID tidak valid dan menghapus path serta URL sementara; job aktif menjadi `interrupted`, cancellation yang belum selesai menjadi `cancelled`. Resume memulai transfer baru dengan batas dua bersamaan, tanpa klaim melanjutkan byte parsial. Riwayat terminal dibatasi 100 job.


## Undo perubahan manual

Menu Resonance menyediakan Undo dengan nama aksi terakhir. Riwayat dibatasi 50 langkah/24 jam. Perintah katalog (Collections, favorit, metadata, playlist, download dan clear cache) membuka konteks pencatatan hanya di dalam transaksi writer SQLite. Registry tabel/kolom pada `history.rs` menghasilkan inverse SQL untuk baris yang berubah; nilai teks memakai literal hex agar Unicode, tanda kutip dan NUL tidak terpotong. Rollback tidak menyisakan event. Undo wajib LIFO, menonaktifkan pencatatan ulang, menaikkan generation dan memakai deferred foreign keys agar relasi playlist pulih atomik. Recent, playback dan pengayaan otomatis tidak dicatat.

Aset yang dihapus secara eksplisit dipindah ke `undo/<event UUID>/<source key>` melalui cleanup yang dapat diulang. Undo mengembalikan audio/cover byte asli dan menyusun ulang manifest; cleanup otomatis tiap 15 detik membuang penampungan setelah event keluar dari batas/umur. File yang terkunci Windows tetap dapat ditunda. LRU otomatis tidak memakai penampungan ini. Ukuran cache/download yang ditampilkan hanya aset aktif, bukan penampungan Undo.

Perubahan queue, rencana download dan preferensi memakai command callback selama sesi; snapshot array immutable dibatasi 50, tanpa serialisasi katalog penuh. Undo transfer aktif membatalkan pekerjaan dan memulihkan rencana sebagai interrupted untuk Resume eksplisit. Play/Next/seek/volume tidak menjadi langkah Undo. Setelah Undo native, frontend menghidrasi hanya view yang sudah dimuat dalam batch 200 dan mempertahankan ID entry/scroll, bukan memuat seluruh katalog.

Fitur baru yang mengubah data harus memasukkan tabel/kolom ke registry, membuka satu konteks transaksi pada aksi manual, dan menyertakan tes inverse beserta relasi/asetnya. Perubahan state sesi mendaftarkan command melalui UndoStore; operasi otomatis tetap di luar konteks. Ini membuat efek samping dan batas pemulihan eksplisit tanpa menyalin seluruh database pada setiap klik.


## Backup katalog dan pemeriksaan konsistensi

Settings mengekspor format JSON `resonance-catalogue` versi 1 dengan Collections, favorit, metadata asli/edit pribadi, waktu penambahan serta playlist (ID/nama/pin/cover/urutan ID sumber). Audio, path privat, URL stream, riwayat pemutaran dan cache tidak disertakan. Ekspor memakai snapshot SQLite yang konsisten dan temporary file/sync/rename; file tujuan harus di luar penyimpanan internal aplikasi.

Impor memvalidasi format/versi, ID sumber, duplikat, referensi playlist, metadata dan cover sebelum menulis. Batas file 512 MiB. Satu transaksi menggabungkan menurut ID YouTube/playlist, mengganti metadata dan playlist yang bertabrakan menurut backup, mempertahankan entri lain serta aset pada perangkat. Edit pribadi tetap dilindungi dari enrichment berikutnya. Seluruh impor menjadi satu perintah Undo. JSON diproses pada blocking pool; frontend hanya menerima jumlah hasil dan menghidrasi view yang sedang dimuat.

Check storage menghitung SHA-256 audio dengan buffer 64 KiB, mencocokkan ukuran, database aset, manifest, sidecar dan folder sumber kanonis. Repair menyusun ulang manifest yang hilang/berbeda, menghilangkan referensi cover hilang, memulihkan orphan manifest valid milik track yang belum dihapus, serta mencabut availability aset hilang/rusak tanpa menghapus Collections/favorit/playlist. ID/hash/ekstensi/nama cover divalidasi; symlink dan direktori bukan milik sumber tidak dipulihkan. Staging tidak diteruskan sebagai byte parsial. File/folder belum lengkap dilaporkan; tidak dihapus saat mungkin ada transfer aktif. Perubahan baris repair masuk Undo, sementara manifest turunan dibangun ulang dari baris aset yang dipulihkan. Manifest aset yang ditolak dilepas agar publikasi berikutnya tidak mengadopsi referensi rusak; transfer baru yang terverifikasi dapat mengganti byte rusak berukuran sama di path SHA semula.

Audit memakai keyset pagination 32 aset dan melepaskan koneksi pembacaan sebelum hashing 64 KiB. Tidak ada mutex aset atau transaksi SQLite selama pemeriksaan file. Progress dan Cancel menggunakan jobId, satu audit aktif per instance. Event progress ke WebView digabungkan maksimal sekitar 10 kali per detik; status selesai/cancel dikirim segera agar ribuan file kecil tidak membanjiri UI. Repair mengambil mutex dan writer hanya untuk batch maksimal 32, lalu memvalidasi ulang generasi, JSON aset, ukuran dan waktu file. Aset yang berubah atau writer sibuk dilewati untuk audit berikutnya. Cancel membatalkan batch yang belum commit; batch selesai tetap berlaku dan bisa di-Undo per batch. Manifest merupakan data turunan; perubahan filesystem sebelum transaksi terputus diperiksa kembali pada audit berikutnya.


Persistensi download v2 menyimpan satu record IndexedDB per job dan urutan stabil. Upgrade dari v1 memigrasikan hanya snapshot yang sudah dipublikasikan dalam satu transaksi versionchange; chunk hilang membatalkan upgrade dan mempertahankan database lama. Perubahan stage/antrean ditulis segera, progress digabungkan setiap 200 ms untuk UI dan maksimal sekali per detik ke disk. Transaksi delta memakai durability strict; perubahan yang gagal disimpan tetap ditandai untuk dicoba ulang. Retry dan Resume menggunakan jobId semula. Jika penyimpanan job awal gagal (misalnya quota penuh), transfer tidak dimulai; baris menjadi interrupted dan dapat di-Resume setelah storage pulih tanpa kehilangan perubahan yang belum tersimpan.


Storage usage dihitung pada worker, tanpa mutex writer: ukuran audio cache/download berdasarkan katalog, ukuran filesystem untuk Undo, staging, database/WAL dan total aset (selisih mencakup sidecar serta orphan). Settings menampilkan seluruh kategori dan peringatan ruang rendah, memakai satuan adaptif agar file staging kecil tidak dibulatkan menjadi nol. UI menyediakan refresh manual; angka adalah ukuran file logis, bukan alokasi blok disk, dan dapat berubah selama transfer. fs2 membaca ruang tersedia/total volume; kegagalan pembacaan ditampilkan sebagai tidak tersedia.

Download/cache melakukan preflight dengan cadangan 256 MiB serta kebutuhan staging+salinan publikasi, memeriksa ulang tiap 8 MiB transfer dan sebelum publikasi. Penolakan ruang rendah atau error I/O tidak memublikasikan availability. Ini headroom, bukan reservasi eksklusif terhadap proses lain di OS; kegagalan disk tetap ditangani sebagai kegagalan job yang dapat di-Retry.

Quarantine audio Undo dibatasi 1 GiB global, 50 langkah, dan 24 jam. Indeks pemilik direktori dimuat sekali per cleanup pass; audio tertua dilepas sebelum aset baru dipindahkan. Aset yang melebihi batas tidak ditahan. Journal katalog tetap tersedia, sehingga Undo memulihkan relasi/metadata tetapi tidak mengklaim offline jika audio sudah dilepas. File terkunci tetap dihitung; penghapusan dicoba ulang pada maintenance.

Undo merekam intent beserta rencana file yang sebelumnya tidak ada di direktori aktif dalam transaksi terpisah sebelum pemindahan. Startup memulihkan intent yang belum commit sebelum cleanup; file yang sejak awal sudah ada tidak dipindahkan kembali. Commit invers katalog sekaligus menghapus intent. Kegagalan runtime juga mencoba mengembalikan file agar Undo bisa diulang. Hook crash dan disk fault hanya aktif pada feature test-tools; tes menggunakan child process miliknya sendiri. Pengujian forced termination mencakup sesudah audio/manifest publikasi, sebelum commit impor, serta sebelum/sesudah commit Undo. SQLITE_FULL diuji melalui max_page_count; ENOSPC/ruang rendah diinjeksikan tanpa memenuhi disk pengguna.


Pengayaan availability pada hasil query memakai satu koneksi SQLite dan prepared statement cache untuk seluruh halaman. Tidak membuka 200 koneksi tambahan untuk halaman 200 track. Benchmark opt-in memakai fixture katalog 100.000 track yang sama untuk mengukur startup katalog, query, mutasi favorit dan memori native; pengukuran frontend dilaporkan terpisah.
