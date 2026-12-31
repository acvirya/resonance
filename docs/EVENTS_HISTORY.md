# Events History

Resonance menyimpan kejadian mentah di profil perangkat. **Settings → Events Log** menampilkan aksi terbaru, identitas aksi, dan urutan event di dalamnya. Log mencakup trek YouTube di dalam dan di luar Collections. Events Log juga memproyeksikan kejadian untuk statistik listening dan ranking Up Next V2.

## Identitas dan urutan

| Field | Arti |
| --- | --- |
| `eventId` | Identitas unik yang stabil saat penulisan ulang. Perlakukan ID sebagai string opak. |
| `eventType` | Nama event dari tabel di bawah. |
| `schemaVersion` | Versi kontrak payload. Event di bawah menggunakan versi 1. |
| `occurredAt` | Waktu kejadian sebagai milidetik Unix UTC. UI menampilkan waktu lokal. Untuk baseline dan pemulihan, nilainya adalah waktu pencatatan. |
| `sequence` | Urutan publikasi yang meningkat dalam satu database. Gunakan untuk menyortir event, termasuk bila jam atau timestamp sama. |
| `actionId` | Identitas aksi yang mengelompokkan semua akibat yang terkait. Aksi independen bisa tersisip di antara dua event yang menunggu resolver atau audio. |
| `origin` | `user` untuk interaksi, `automatic` untuk kerja otomatis, `cascade` untuk konsekuensi penghapusan katalog, `undo` untuk perubahan kebalikan, dan `bootstrap` untuk pengisian awal. Origin grup mengikuti aksi pemicu. |
| `payload` | Data khusus event. `youtubeId` mengidentifikasi video, `queueId` mengidentifikasi antrean, dan `queueEntryId` mengidentifikasi satu kemunculan trek. `playbackSessionId` mengidentifikasi satu pemutaran trek, termasuk ketika antrean mengulang kemunculan yang sama. |

Setiap perubahan menghasilkan baris sendiri. Aksi yang memengaruhi beberapa trek memakai `actionId` yang sama. Percobaan tanpa perubahan, pemilihan baris, pemuatan metadata, dan prebuffer tidak membuat event yang meniru interaksi. Trek yang dilewati sebelum audio dimulai dapat mempunyai `playback_skip` tanpa pasangan `playback_start` dan `playback_end`.

## Playback dan antrean

Indeks antrean berbasis nol. Posisi dan durasi dalam payload berupa milidetik. Field nullable disimpan sebagai `null` ketika belum diketahui atau tidak berlaku.

| Event | Payload | Kapan dicatat |
| --- | --- | --- |
| `playback_start` | `youtubeId`, `queueId`, `queueEntryId`, `playbackSessionId`, `startPositionMs`, `durationMs` (nullable), `trigger` | Engine mulai memutar trek dalam sesi baru. Trigger bisa berupa `direct_play`, `next`, `previous`, `repeat`, `up_next`, `session_restore`, `playlist`, `queue`, atau `retry`. Melanjutkan sesi yang sudah dimulai setelah pause atau buffering memakai sesi yang sama. |
| `playback_end` | `youtubeId`, `queueId`, `queueEntryId`, `playbackSessionId`, `endPositionMs`, `playedMs`, `reason`, opsional `positionEstimated` | Satu event saat sesi berakhir. Alasan mencakup `completed`, `skipped`, `stopped`, `error`, `app_closed`, `renderer_restarted`, dan `interrupted`. `playedMs` mengukur waktu media yang berjalan, di luar lompatan seek, pause, dan buffering. Pemulihan menggunakan checkpoint terakhir dan menandainya dengan `positionEstimated: true`. |
| `playback_skip` | `youtubeId`, `queueId`, `queueEntryId` (nullable untuk saran yang belum masuk antrean), `playbackSessionId` (nullable), `positionMs` (nullable), `reason` | Trek awal ditinggalkan sebelum selesai atau kandidat dilewati dalam navigasi karena offline atau gagal. Alasan mencakup `manual_next`, `direct_play`, `previous`, `queue_removed`, `offline_unavailable`, `source_unavailable`, dan `playback_error`. Satu kandidat muncul paling banyak sekali per aksi. |
| `queue_reset` | `queueId`, `reason` | Antrean sebelumnya yang berisi trek dikosongkan (`cleared`) atau diganti (`replaced`). Antrean penerus memakai ID baru. Reset mewakili pengosongan seluruh antrean. |
| `queue_add` | `youtubeId`, `queueId`, `queueEntryId`, `index`, `source`, `intent` (opsional untuk data lama) | Satu kemunculan masuk ke Playing Tracks. `intent` membedakan `single`, `group`, `suggestion` (dipilih langsung), dan `autoplay` (diambil oleh navigasi otomatis atau Next di ujung antrean). Undo memakai `group` dan tidak memberi bonus baru. Mengisi daftar saran Up Next saja belum menyentuh Playing Tracks. |
| `queue_remove` | `youtubeId`, `queueId`, `queueEntryId`, `previousIndex` | Kemunculan dihapus dari Playing Tracks. Penghapusan kelompok memakai indeks sebelum aksi. |
| `queue_reorder` | `youtubeId`, `queueId`, `queueEntryId`, `fromIndex`, `toIndex` | Satu kemunculan dipindah. Pergeseran otomatis kemunculan lain tersirat dari perpindahan itu. |
| `queue_repeat_toggle` | `queueId`, `fromMode`, `toMode` | Pengguna mengubah repeat. Nilai yang tersimpan `off`, `one`, atau `all`. |
| `queue_shuffle_toggle` | `queueId`, `fromEnabled`, `toEnabled` | Pengguna mengubah shuffle. Nilai berupa boolean. |

Seek memperbarui checkpoint. Previous menavigasi kemunculan yang masih berada di Playing Tracks. `playback_seek` dari versi lama tetap terbaca dalam riwayat dan ekspor.

Contoh berganti trek lewat klik ganda saat trek sebelumnya masih berbunyi. Antrean berubah lebih dahulu dan menghasilkan `queue_reset` → `queue_add`. Saat sumber pengganti siap, engine mencatat `playback_skip` → `playback_end` untuk trek lama dan `playback_start` untuk trek baru. Kelima event memiliki `actionId` yang sama. Jika resolver gagal dan audio lama masih berbunyi, aksi dapat berisi event antrean saja. Untuk Next yang berhasil tanpa mengganti antrean, rangkaiannya lazimnya `playback_skip` → `playback_end` → `playback_start`. Jika Next mengambil saran, `queue_add` dengan sumber `up_next` dicatat saat saran masuk ke Playing Tracks.

## Katalog

| Event | Payload | Kapan dicatat |
| --- | --- | --- |
| `collection_add` | `youtubeId` | Keanggotaan Collections mulai berlaku, termasuk lewat Favorite, playlist, atau download. |
| `collection_remove` | `youtubeId` | Keanggotaan Collections berakhir. |
| `favorite_add` | `youtubeId` | Status Favorite mulai berlaku. |
| `favorite_remove` | `youtubeId` | Status Favorite berakhir, termasuk dampak penghapusan dari Collections. |
| `playlist_add` | `youtubeId`, `playlistId` | Trek masuk ke playlist. |
| `playlist_remove` | `youtubeId`, `playlistId` | Trek keluar dari playlist, termasuk saat playlist atau keanggotaan Collections dihapus. |

Penghapusan dari Collections dapat menghasilkan `collection_remove`, `favorite_remove`, dan beberapa `playlist_remove` untuk trek yang sama. Undo membuat aksi tersendiri dan mencatat keanggotaan yang pulih. Impor katalog mencatat selisih keanggotaan playlist. Jika urutan trek dalam playlist berubah saat impor, keanggotaan tetap sama. Pada pengisian awal, seluruh anggota Collections dicatat terlebih dahulu sebagai `collection_add`, kemudian seluruh favorit yang termasuk Collections sebagai `favorite_add`. Tiap tahap menggunakan satu aksi dengan origin `bootstrap`. Waktu asli penambahan tidak direkonstruksi. Playlist lama mulai dicatat sejak perubahan berikutnya.

## Penyimpanan dan pemulihan

| Domain | Pemilik dan penyimpanan |
| --- | --- |
| Track Metadata | Catalogue menyimpan metadata sumber serta edit di tabel `tracks` dan indeks pencarian di `data/local.db`. |
| Track Characteristics | Audio Features memiliki tabel `feature_*` di `data/local.db`. Transaksi SQLite yang sama menjaga tautan karakteristik saat keanggotaan atau aset berubah. |
| User Preferences | Pengaturan eksplisit dimiliki modul masing-masing. Preferensi native memakai tabel `settings` di `data/local.db`, dan preferensi UI memakai penyimpanan WebView. |
| Event Logs | `data/events.db` menyimpan event dan indeks aksi. Event katalog masuk ke outbox `local.db` dalam transaksi perubahan katalog. Playback memasukkan batch lewat IPC asinkron. Publisher memindahkan maksimal 512 baris per transaksi dan memakai ID unik untuk deduplikasi saat retry. |

Skema fisik `events.db` memakai SQLite `user_version=7`. Di versi 6, penghitung mencampur pemutaran lokal dan impor dari perangkat lain. Saat membuka versi 6, aplikasi membuat salinan lengkap `data/events-v6-<uuid>.backup.db`, memeriksa integritasnya, lalu menyimpannya sebelum memulai ulang riwayat aktif dan statistik satu kali. Jika pencadangan gagal, migrasi berhenti sebelum penghapusan. Koleksi dan playlist tetap berada di `local.db`.

Nomor urut memakai `AUTOINCREMENT` agar cursor proyeksi tetap maju setelah retensi menghapus event. `schemaVersion` pada event tetap menetapkan kontrak payload. Playback memvalidasi draft saat masuk IPC. Draft individual yang gagal validasi dilaporkan melalui indeks dalam batch. Draft yang valid tetap dipublikasikan, dan kegagalan transaksi penyimpanan tetap dapat dicoba ulang.

Jika payload lama rusak, pembaca menampilkan penanda di detail tanpa mengubah data mentah. Events Log menampilkan `Unknown date` untuk waktu yang tak dapat ditampilkan. Transfer melewati event yang gagal validasi. Lihat [riwayat interaksi antarperangkat](CATALOGUE_SYNC_PLAN.md#riwayat-interaksi-antarperangkat) untuk kompatibilitas Undo dan pemulihan event yang terlewat.

Pemulihan sesi saat tutup aplikasi, reload renderer, dan startup berikutnya menggunakan checkpoint posisi terakhir. Jika proses berhenti sebelum batch playback mencapai penyimpanan native, event pada batch tersebut bisa hilang. Peristiwa katalog yang sudah commit tetap bisa dipublikasikan dari outbox setelah restart. Riwayat bersifat lokal dan bertahan antarsesi.

V2 menyimpan raw event selama 90 hari, statistik harian selama 18 bulan kalender, dan total historis per trek tanpa batas waktu. Koreksi sesi yang tiba setelah tanggal laporannya dipangkas memperbarui total seumur hidup. Batas retensi harian disimpan agar tanggal yang sudah dipangkas tidak muncul kembali saat jam perangkat mundur. Penghapusan dimulai otomatis setelah verifikasi pengisian awal dan pemulihan backup agregat berhasil. Backup menyimpan identitas database asal. Pemeliharaan menjaga backup dari database berbeda atau dengan cursor lebih baru, lalu melaporkan konflik di statistik listening. Event katalog yang dihasilkan Undo menyimpan `undoOfActionId` untuk mengembalikan sinyal decay sebelumnya. [Retensi dan agregasi](RECOMMENDATION_PLAN.md#v2--statistik-listening-dan-retensi)

**Settings → General → Data snapshots** menyediakan dua ekspor SQLite mandiri. *Export listening history* mencakup `events` dan `actions`, termasuk outbox yang sudah tersimpan ketika ekspor dimulai. *Export track characteristics* menyertakan `feature_links` aktif, payload karakteristik yang dirujuk, dan tag genre serta mood di `feature_tags`. Tag dihubungkan lewat `audio_sha` dan `profile`. Kolom `version` menandai aturan ekstraksi dan kolom `tags` berisi JSON dengan daftar label dan tingkat `primary` atau `secondary`. Baris dengan daftar kosong menunjukkan bahwa ekstraksi selesai dan tidak ada label yang mencapai ambang cakupan. Keduanya bisa diperiksa di SQLite dan digunakan untuk analisis. Gunakan backup Catalogue untuk restore Collections dan playlist. Snapshot SQLite ini belum memiliki alur impor di aplikasi.
