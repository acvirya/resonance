# Transisi arsitektur Resonance

Resonance akan memperjelas batas modul di dalam aplikasi Tauri dan SvelteKit yang sama. Kepemilikan data dan aturan bisnis menentukan batas setiap modul. SQLite dan penyimpanan aset tetap bisa dipakai bersama melalui kontrak yang jelas. Implementasi yang berlaku dijelaskan di [ARCHITECTURE.md](ARCHITECTURE.md).

## Urutan dan progres

| Tahap | Status | Hasil yang dituju |
| --- | --- | --- |
| 1. YouTube Resolver | Selesai di backend | Pencarian track dan artist, metadata YouTube Music, deskripsi video, serta pemilihan dan resolusi extractor kini berada dalam satu modul native. Playback, Downloads, dan ekstraksi AI memakai resolver bersama. |
| 2. Catalogue dan Media Storage | Selesai di backend | Catalogue memiliki keanggotaan, playlist, favorit, Recents, metadata efektif, dan backup. Media Storage memiliki cache, audio offline, manifest, staging, audit, batas disk, dan penampungan audio untuk Undo. |
| 3. LLM Metadata Extractor | Selesai di backend | LLM Metadata Extractor memiliki konfigurasi, antrean, proposal, review, dan usage. Catalogue menerapkan usulan serta mengelola edit pengguna, FTS, dan Undo. |
| 4. Playback dan Downloads | Selesai di backend dan frontend | Playback memiliki queue, identitas entry, shuffle/repeat, sesi, prebuffer, proxy, dan UI player. Downloads memiliki antrean persisten, deduplikasi sumber, retry, progress, pembatalan, dan auto-download. UI dan tes unit mengikuti batas kedua modul. |

## Hasil tahap 1

- `src-tauri/src/youtube_resolver/` memiliki kebijakan fallback berurutan per operasi, validasi identitas dan URL audio, serta cache metadata sumber.
- `src-tauri/src/online.rs` merakit data katalog dan hasil resolver di batas IPC. Tahap 4 memindahkan transfer audio, prebuffer, dan proxy dari lapisan ini ke modul masing-masing.
- Fixture native mencakup fallback dan persistensi pilihan extractor, pagination artist, cache metadata di beberapa konsumen, penggabungan hasil dengan katalog melalui IPC, dan pemakaian audio cache dari alur pemutaran dan unduhan.
- Smoke test NewPipe bawaan lulus di Windows untuk path verbatim dan direktori dengan spasi. Tes native lainnya memakai fixture lokal.
- Regresi browser lulus untuk Explore, prebuffer, playback offline, Downloads, dan Metadata Manager.

## Hasil tahap 2

- `src-tauri/src/catalogue/` memiliki query dan indeks pencarian, mutasi katalog, pemilihan kandidat auto-download, serta impor, ekspor, dan backup. `Track` tetap menjadi bentuk data yang dipertukarkan melalui IPC.
- `src-tauri/src/media_storage/` memiliki siklus hidup audio dan cover, referensi aset SQLite, cache dan eviction, pengukuran ruang, audit, staging, serta pemindahan file untuk Undo. Playback dan Downloads menggunakan handle penyimpanan untuk membaca atau menerbitkan aset.
- Kedua modul memakai satu database lokal melalui `persistence.rs`. Penghapusan dari Collections mencatat mutasi katalog dan jadwal cleanup dalam satu transaksi. `history.rs` mengoordinasikan Undo katalog dan aset. Generation sumber dan invalidasi transfer cache dibagi oleh seluruh handle penyimpanan dalam satu profil.
- Kontrak IPC, skema SQLite, dan layout file tetap sama. Tes IPC menggunakan state terpisah untuk memeriksa status offline, cover, audit, clear cache, Delete Download, dan pemulihan file melalui Undo.
- Tes native memeriksa pembatalan audit saat hashing, validasi ulang sebelum repair, publikasi audio yang terputus, simulasi disk penuh, dan invalidasi transfer cache lintas handle.

## Hasil tahap 3

- `src-tauri/src/llm_metadata/` memakai skema model, opsi reasoning, harga, proposal, dan usage bersama untuk OpenRouter dan OpenAI. ID model mencantumkan layanan dan ID model sumber. Worker memakai YouTube Resolver untuk mengambil judul dan deskripsi video, lalu memilih adapter dari konfigurasi aktif. Job OpenRouter Batch yang sudah dikirim menyimpan konfigurasi asal untuk pengambilan hasil. OpenAI memakai API key atau OAuth ChatGPT sesuai satu mode aktif. Sistem operasi melindungi API key dan kunci enkripsi sesi OAuth per profil.
- `src-tauri/src/catalogue/metadata.rs` memiliki snapshot metadata sumber, proyeksi metadata efektif, edit manual, penerapan field yang disetujui, dan reset. Catalogue memperbarui indeks judul multibahasa dan mencatat satu tindakan Undo untuk tiap konfirmasi, termasuk konfirmasi massal.
- Extractor dan Catalogue memakai koneksi ke SQLite profil yang sama. Review memeriksa keanggotaan, kelayakan, dan token proposal di transaksi yang dipakai Catalogue untuk menulis. Reset membatalkan hasil ekstraksi lama di transaksi yang sama. Indeks kelayakan milik Catalogue mendukung antrean otomatis saat keanggotaan atau metadata berubah.
- Versi skema, command IPC, payload, dan event Metadata Manager tetap sama. Tes IPC mencakup pencarian judul alternatif setelah konfirmasi dan munculnya kembali proposal setelah Undo. Tes migrasi mencakup pemulihan job, konfigurasi, dan usage lama sesuai versi asal.

## Hasil tahap 4

- `src-tauri/src/playback/` memiliki resolusi sumber playback, prebuffer dan proxy loopback. Playback membaca aset melalui cache Media Storage dan meminta URL sumber melalui YouTube Resolver. `src/lib/playback/` memiliki player, queue, shuffle/repeat, sesi IndexedDB, UI, dan tes unit. Saat Catalogue memperbarui metadata, queue mempertahankan identitas setiap kemunculan dan entri yang sedang aktif.
- `src-tauri/src/downloads/` memiliki transfer native, progress, pembatalan per job atau sumber, dan batas satu transfer aktif. Catalogue menyiapkan izin dan keanggotaan. Media Storage menerbitkan aset dan bisa mempromosikan cache menjadi download. `src/lib/downloads/` memiliki antrean persisten, retry, pemulihan, kebijakan auto-download, UI, dan tes unit.
- `src-tauri/src/catalogue_actions.rs` mengoordinasikan pembatalan download sebelum penghapusan di Catalogue. `online.rs` menggabungkan hasil pencarian dan metadata sumber dari YouTube Resolver dengan Catalogue. Tauri merakit state setiap modul pada profil yang sama.
- Nama command IPC, event progress, serta format SQLite dan IndexedDB tetap sama. Tes IPC mencakup prebuffer dari cache, promosi aset yang sama lewat Downloads, resolusi offline, serta Delete Download dan Undo.
- Validasi di Windows host mencakup pencarian, playback, download YouTube, dan pemulihan sesi. Dalam benchmark IndexedDB dengan 5.000 entri, satu edit metadata sekarang hanya menulis 200 entri. Chunk yang berubah, revisi metadata, dan checkpoint dipublikasikan dalam satu transaksi. [Hasil benchmark dan verifikasi installer](PROJECT_SPEC.md#5-benchmark-dan-pengujian-ketahanan).

## Kontrak yang dipertahankan

- ID video YouTube tetap menjadi identitas sumber. Setiap kemunculan di queue punya `queueEntryId`. Aset memiliki hash dari byte audio. UI bisa menggabungkan data dari ketiganya untuk ditampilkan.
- YouTube Resolver memakai `Track` sebagai tipe hasil bersama. Koordinasi online menggabungkan hasil resolver dengan metadata efektif milik Catalogue sebelum mengirimkannya ke UI.
- Aksi lintas modul memiliki alur koordinasi eksplisit. Penghapusan dari Collections mengoordinasikan pembatalan download, perubahan keanggotaan, jadwal cleanup, dan Undo. Pemeriksaan generasi aset tetap mencegah transfer lama memublikasikan ulang audio.
- Selesaikan tiap tahap dalam commit atomik dengan tes regresi. Pertahankan kontrak IPC dan format data pada tahap pemisahan kode. Uji kegagalan sumber dengan fixture dan gunakan simulasi jika menyentuh skenario disk penuh.

## Fitur setelah transisi

- **Audio Feature Extractor** dan **Recommendation** direncanakan untuk Up Next berbasis karakteristik audio. Ekstraksi membaca aset lengkap melalui Media Storage. Recommendation memakai karakteristik berversi dan status Catalogue, lalu Playback menjalankan hasilnya. Tahapan, kriteria selesai, dan lingkup v2 ada di [rencana sistem rekomendasi](RECOMMENDATION_PLAN.md).

## Audit worker dan usulan koordinasi lintas modul

Audit statis 28 Desember 2026 pada `2e8c805`. Bagian ini mencatat temuan dan usulan untuk dibahas. Belum ada pengukuran request serentak atau bukti bahwa konkurensi menyebabkan HTTP 403.

### Kepemilikan dan batas saat ini

| Pekerjaan | Pemilik dan perilaku | Batas yang perlu diperhatikan |
| --- | --- | --- |
| Startup dan pemulihan | [Tauri](../src-tauri/src/lib.rs) memulai worker native. [Layout](../src/routes/+layout.svelte) menghubungkan Sync, Downloads, Home, Radio, dan [pemulihan sesi](../src/lib/services/app-startup.ts). | Worker native dan pemulihan UI bisa berjalan bersamaan. Sumber status bersama perlu tersedia sebelum keduanya mulai. |
| Sync | [Frontend](../src/lib/catalogue-sync/sync.svelte.ts) memeriksa setiap 15 menit dan saat koneksi atau visibilitas berubah. [Backend](../src-tauri/src/catalogue_sync/mod.rs) memeriksa jadwal per akun, mengunci operasi dan menangani pembatalan. | `busy` berasal dari kunci yang juga digunakan untuk preview dan pengelolaan perangkat. [UI](../src/lib/catalogue-sync/SyncSettings.svelte) menggabungkannya dengan dua flag lokal. Bedakan sinkronisasi data dari operasi akun. |
| Downloads dan audio analisis | [Antrean IndexedDB](../src/lib/downloads/downloads.svelte.ts) mengatur deduplikasi, retry dan jeda. [Backend](../src-tauri/src/downloads/mod.rs) memakai kunci per video dan satu slot bersama untuk transfer unduhan dan audio sementara MERT. | Slot tidak membedakan prioritas. [Transfer](../src-tauri/src/downloads/transfer.rs) dapat mengirim beberapa request range untuk satu job. Jeda antrean frontend tidak berlaku otomatis pada pengambilan audio MERT. |
| Subscription News | [Worker](../src-tauri/src/subscriptions.rs) memeriksa satu channel per giliran, menyimpan jadwal di SQLite dan menunggu 5 detik. Kesalahan YouTube HTTP 403/429 mengatur jeda 30 menit untuk semua channel. | Jeda berlaku hanya pada subscriptions. Kegagalan menyimpan hasil memicu jeda 60 detik. |
| Metadata AI | [Worker](../src-tauri/src/llm_metadata/worker.rs) memisahkan pengisian antrean dan pemrosesan. [Provider](../src-tauri/src/llm_metadata/providers.rs) mengambil teks video, lalu menghubungi layanan AI. | Kendalikan akses YouTube saat mengambil teks. Lepaskan izin sebelum menunggu model atau batch. Kuota dan retry AI tetap milik modul. |
| Ekstraksi MERT | [Extractor](../src-tauri/src/audio_features/extractor.rs) menangani jadwal, Run now, benchmark, pembatalan, baterai dan suhu. [Input](../src-tauri/src/audio_features/extractor/input.rs) memasok chunk melalui antrean terbatas. [Settings](../src/lib/recommendation/RecommendationSettings.svelte) membaca status tiap 2,5 detik. | Pisahkan menunggu audio, decoding, inferensi dan cooldown. [Instalasi model](../src-tauri/src/audio_features/package.rs) memakai jaringan terpisah. |
| Explore | [Pencarian](../src-tauri/src/youtube_resolver/search.rs) dan [artist](../src-tauri/src/youtube_resolver/artists.rs) dapat menggabungkan beberapa sumber paralel. [Enrichment](../src/lib/stores/online.svelte.ts) memakai hingga tiga worker. | Generasi pencarian mencegah hasil lama masuk UI, tetapi permintaan yang sudah dikirim bisa tetap berjalan. [Metadata](../src-tauri/src/youtube_resolver/music_metadata.rs) juga bisa memicu fallback. |
| Playback dan Radio | [Playback](../src-tauri/src/playback/mod.rs) menangani cache, resolusi dan prebuffer. [Proxy](../src-tauri/src/playback/proxy.rs) membuka stream dan range. [Home](../src/lib/recommendation/home-discovery.svelte.ts) dan [Up Next](../src/lib/playback/radio-queue.svelte.ts) memanggil `online_radio` yang sama. | Tandai tujuan setiap panggilan. [Resolver](../src-tauri/src/youtube_resolver/mod.rs) bisa menjalankan dua provider sekaligus. [Android](../src-tauri/src/youtube_resolver/android.rs) membatasi tiga panggilan bridge, bukan seluruh jaringan. [Rekomendasi lokal](../src-tauri/src/recommendation/mod.rs) tidak membutuhkan slot YouTube. |
| Storage dan Catalogue | [Pemeliharaan](../src-tauri/src/catalogue/mod.rs) menjalankan backup saat startup, pemeriksaan backup per jam dan pemeliharaan aset tiap 15 detik. [Audit](../src-tauri/src/media_storage/audit.rs) punya ID, progress dan pembatalan. [Storage Usage](../src/lib/components/StorageUsage.svelte) menyegarkan ukuran tiap 5 detik saat terbuka. | [Settings](../src/lib/components/settings/StorageSettings.svelte) menyimpan sebagian status di tingkat modul Svelte. Batasi pekerjaan disk berat dan pertahankan validasi aset. [Relokasi](../src-tauri/src/profile/location.rs) memerlukan eksklusivitas saat perpindahan aktual. |
| Event dan statistik | [Publisher](../src-tauri/src/event_log/mod.rs) menerbitkan outbox dan mengagregasi secara lokal. Jeda 25 ms saat ada pekerjaan dan 3 detik saat idle. [Error log](../src/lib/services/error-log.ts) memiliki pembersihan sendiri. | Pertahankan urutan, transaksi dan retensi. Laporkan backlog bila perlu, tanpa membuat satu task per event. |
| Pembaruan | [Update](../src-tauri/src/updates.rs) memeriksa setelah 30 detik lalu setiap hari. [Installer](../src-tauri/src/updates/desktop.rs) memiliki pengaman penulis tunggal. | Pisahkan jaringan pembaruan dari YouTube. Periksa pekerjaan kritis sebelum restart. |

### Batas Task Manager yang diusulkan

1. Buat satu registry di state Tauri per proses. Modul mendaftarkan pekerjaan pada awal operasi aktual dan menutupnya lewat guard pada sukses, error, pembatalan atau pelepasan future. Bedakan `queued`, `waiting`, `running`, `cancelling` dan hasil akhir. Simpan alasan tunggu, waktu mulai, progress opsional, jenis pekerjaan, ID eksekusi dan ID induk. Hindari token, URL bertanda tangan, teks prompt dan data akun.
2. Sediakan snapshot dan perubahan berurutan untuk satu store Svelte. Pasang listener sebelum membaca snapshot, abaikan revisi lama dan ambil ulang snapshot jika ada celah. Ringkas progress yang sering berubah. Gunakan selector seperti `isRunning('sync.transfer')` untuk tampilan. Pemeriksaan eksklusivitas harus atomik di backend karena status UI bisa kedaluwarsa.
3. Pertahankan antrean persisten, jadwal, checkpoint, retry dan aturan bisnis di pemiliknya. Registry hanya melaporkan pekerjaan aktif dan ringkasan antrean. Setelah restart, modul memulihkan pekerjaan dari penyimpanan masing-masing. Jangan menganggap pekerjaan lama masih berjalan.
4. Tambahkan pengatur izin terpisah untuk resolusi YouTube, transfer audio, disk berat dan inferensi. Izin berlaku hanya selama sumber daya dipakai. Jangan menunggu izin sambil memegang transaksi SQLite atau mutex aset. Jangan meminta izin yang sama lagi dari fungsi anak. Lepaskan izin sebelum backoff. Pembatalan harus membuang permintaan yang menunggu dan menunggu operasi native berhenti sebelum mengembalikan kapasitas.
5. Untuk YouTube, uji satu operasi latar belakang aktif dengan jeda 5 detik setelah selesai, termasuk gagal. Prioritaskan playback dan seek, lalu aksi eksplisit, lalu persiapan lagu berikutnya, kemudian batch otomatis. Beri kesempatan pekerjaan lama saat kapasitas tersedia. Pisahkan stream aktif dari resolusi agar lagu panjang tidak menahan semua pencarian. Jangan memutus stream untuk memprioritaskan job baru.
6. Ukur operasi logis dan panggilan provider secara terpisah. Satu operasi dapat menghasilkan beberapa permintaan jaringan. Bedakan respons 429 dan petunjuk Retry-After, kegagalan akses video tertentu, serta 403 pada URL media. Jangan mengubah satu kegagalan menjadi blokir semua modul. Awali dengan pencatatan lokal dan fixture, lalu tetapkan batas berdasarkan hasil pengukuran.

### Urutan penerapan dan pengujian

- Mulai dengan Sync, audit storage dan transfer Downloads. Uji perpindahan tab, penutupan jendela, pembatalan, kegagalan IPC dan restart. Verifikasi bahwa operasi akun tidak menyalakan status transfer Sync.
- Tambahkan tujuan panggilan di batas IPC dan resolver. Ukur konkurensi, waktu tunggu, waktu sampai audio mulai, pembatalan dan hasil per provider. Uji dengan jam simulasi dan fixture HTTP tanpa mengirim trafik massal ke YouTube.
- Aktifkan batas untuk pekerjaan otomatis, lalu uji playback saat subscription, AI, enrichment dan MERT bersamaan. Pastikan cache dan playback lokal tetap langsung tersedia, permintaan lama tidak menumpuk, dan job yang dibatalkan tidak menghabiskan slot.
- Koordinasikan pekerjaan disk dan GPU setelah profil menunjukkan persaingan. Uji audit bersamaan dengan publikasi audio, backup dan sync. Pastikan proteksi termal tetap berlaku. Pertahankan timer UI, debounce, virtual scrolling, cover loader dan watchdog playback di modul masing-masing.

### Implementasi pengelolaan tugas dan izin YouTube

Backend menyimpan pekerjaan aktif di `src-tauri/src/tasks.rs`. UI membaca `task_snapshot` melalui store bersama dan memakai revisi `tasks-changed` untuk mengejar perubahan yang terjadi selama pembacaan. Pekerjaan hilang dari daftar saat guard dilepas. Antrean persisten, hasil akhir, retry dan kebijakan jadwal tetap milik modul masing-masing.

Registry mencatat transfer Sync, audit storage, transfer unduhan, ekstraksi metadata AI, pemeriksaan channel, ekstraksi dan benchmark karakteristik audio, instalasi MERT serta pemeriksaan pembaruan. Operasi YouTube punya entri tersendiri. Status transfer Sync berasal dari registry. Download History memakai alasan `higher_priority` untuk menunjukkan jeda sementara.

| Prioritas | Pekerjaan | Aturan |
| --- | --- | --- |
| 1 | Resolusi playback, pembukaan stream dan seek yang perlu jaringan | Satu jalur khusus, terpisah dari antrean umum |
| 2 | Pencarian trek, artist dan isi channel | Didahulukan di antrean umum |
| 3 | Radio untuk queue dan prebuffer | Menunggu pencarian dan mendahului pekerjaan otomatis |
| 4 | Unduhan manual dan otomatis, metadata, deskripsi AI, subscription, radio Home dan audio analisis | Menunggu prioritas lebih tinggi dan jeda otomatis |

Task Manager menampilkan slot jaringan pada pekerjaan aktif dan riwayat. Satu pekerjaan induk dapat memiliki beberapa tahap dengan ID induk yang sama. Setiap slot menerima satu operasi logis pada satu waktu.

| Slot | Operasi |
| --- | --- |
| 1A Playback & Prebuffer | Resolusi sumber, probe, persiapan awal atau penuh, serta stream dan seek yang membutuhkan jaringan. |
| 1B Explicit User Request | Explore, pencarian artis, daftar kanal, Load More dan radio yang diminta langsung. |
| 2 YouTube Auto-Request | Download termasuk permintaan manual, deskripsi video untuk AI, metadata YouTube Music, radio otomatis, subscription news, artwork yang diambil backend, dan audio untuk analisis. |
| 3 Others | OpenAI, OpenRouter, autentikasi, Google Drive, pemeriksaan dan unduhan pembaruan, serta paket MERT. |

Slot 1A dan 1B dapat aktif bersamaan. Slot 2 menunggu keduanya bebas, reservasi playback selesai, dan cooldown YouTube 10-12 detik berakhir. Playback langsung dapat mendahului transfer otomatis yang masih berjalan. Download melepas slot di batas rentang yang tervalidasi. Operasi yang tidak dapat dijeda diselesaikan dahulu. Slot 3 independen dari YouTube. Metadata extraction melepas slot 2 sebelum menunggu slot 3. Android mempertahankan izin JNI hingga panggilan native berakhir meski pemanggil sudah timeout.

Slot berlaku untuk operasi jaringan backend. File lokal, cache lengkap, bagian buffer yang sudah tersedia, gambar yang dimuat langsung oleh WebView dan halaman yang dibuka di browser eksternal berada di luar antrean. Satu operasi dapat mencakup beberapa request provider atau rentang audio. Decoder memakai slot 1A tanpa membuat entri riwayat baru untuk setiap rentang.

Playback memeriksa unduhan, cache lengkap dan rentang prefix yang tersedia sebelum meminta akses jaringan. Seek yang dilayani buffer pemutar tidak membuat request baru. Izin proxy dilepas setelah header diterima agar lagu panjang tidak mengunci jalur playback. Resolusi playback masih dapat memakai dua provider secara bersamaan.

Transfer yang mendukung HTTP Range dan memiliki validator kuat menyerahkan slot setelah respons selesai dan sebelum meminta rentang berikutnya. Transfer menyimpan posisi dan tiket asal. Jika server mengubah objek, validasi memicu pengambilan ulang yang aman. Respons tunggal tanpa dukungan resume diselesaikan dahulu. Pembatalan menghapus tiket yang menunggu. Belum ada jaminan batas waktu tunggu untuk batch otomatis saat permintaan prioritas tinggi terus datang.
