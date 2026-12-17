# Rencana sistem rekomendasi Resonance

**Status** · Ranking lokal memakai V2. Home menampilkan histori dengar, mix personal, mix hibrida, serta insight mingguan genre dan mood.

## Tujuan dan ruang lingkup

- **Karakteristik audio** membatasi jarak arousal dan kelas vokal untuk Up Next lokal. Kemiripan bagian dominan menjadi dasar ranking.
- **V2** menyesuaikan kemiripan audio dengan preferensi dan statistik listening. Semua profil memakai V2 untuk batch Up Next lokal dan mix Home.
- **Events History** menyimpan kejadian mentah untuk debugging, recent history, pemrosesan ulang dalam jendela retensi, dan sinkronisasi jika fitur itu tersedia. Kontrak pencatatan ada di [Events History](EVENTS_HISTORY.md).

Unit rekomendasi adalah rekaman yang diwakili oleh YouTube ID. Cover, live version, dan instrumental version dengan ID berbeda bisa memiliki karakteristik dan hasil rekomendasi berbeda. Up Next sudah memakai ranking lokal seperti dijelaskan di bawah. [Home](#home--rekomendasi-dan-insight-harian) memakai sebagian sinyal yang sama untuk membentuk pilihan lintas sesi.

## Batas modul

| Modul | Tanggung jawab |
| --- | --- |
| Catalogue | Keanggotaan Collections, identitas YouTube, dan metadata yang ditampilkan. |
| Media Storage | Audio terbit, hash, generasi aset, akses baca, cache, unduhan, dan ketersediaan offline. |
| Downloads | Transfer audio yang diminta pengguna, termasuk transfer sementara untuk analisis. |
| Audio Feature Extractor | Antrean analisis, preprocessing, inferensi, dan penyimpanan hasil berversi. |
| Events Log | Proyeksi sesi, interaksi antrean, dan transisi keanggotaan. Menyediakan snapshot riwayat per batch. |
| Recommendation | Kelayakan kandidat, dua tahap ranking, serta diagnosis hasil. |
| Playback | Seed, batch Up Next, konsumsi saran, aturan shuffle dan repeat, serta pembatalan request lama. |

Recommendation membaca karakteristik, pengaturan, dan status katalog dalam satu snapshot SQLite. Events Log menyediakan snapshot terpisah dari proyeksi listening yang sudah diverifikasi. Recommendation menghitung decay dan skor dari sinyal tersebut. V2 menggunakan penyesuaian netral selama snapshot histori belum tersedia. Playback menjalankan hasil ranking melalui kontrol queue yang sudah ada. Queue Drawer menyediakan pilihan sumber **Offline** dan **Radio**. Kedua sumber menggunakan alur Up Next, deduplikasi, dan pembatalan ketika antrean diganti. [Arsitektur radio saat ini](ARCHITECTURE.md#ui-playback-dan-desktop)

```mermaid
flowchart LR
    Downloads["Downloads"] -->|Transfer sementara yang diminta pengguna| Media["Media Storage"]
    Media -->|Audio lengkap dan hash| Extractor["Audio Feature Extractor"]
    Extractor --> Store["Karakteristik audio berversi"]
    Catalogue["Catalogue"] -->|Identitas dan status trek| Recommendation
    Events["Events Log"] -->|Sinyal listening terverifikasi| Recommendation
    Store --> Recommendation
    Playback -->|Seed dan pengecualian sesi| Recommendation
    Recommendation -->|Hingga 25 trek| UpNext["Up Next"]
    UpNext --> Playback
```

## V1 · Audio Feature Extractor

### Data karakteristik

| Keluaran | Representasi v1 |
| --- | --- |
| **Section embeddings** | Vektor per grup dominan, durasi gabungan grup, interval setiap kemunculan, dan total cakupan. Pakai MERT L8–L10 dengan bobot `1:1:2`. Simpan vektor sebagai FP16 setelah validasi terhadap baseline FP32. |
| **Arousal** | Satu skor trek penuh pada skala DEAM 1–9, dari probe Ridge L9 dengan pooling berbobot durasi. |
| **Instrumentalness** | Probe L7 memberi skor sigmoid per chunk. Simpan jumlah chunk yang memenuhi ambang, jumlah seluruh chunk yang dianalisis, serta rata-rata skor vokal berbobot durasi dan skor puncak untuk diagnosis. Kelas trek ditentukan dari rasio jumlah chunk. |
| **Genre logits** | 24 logit independen `float32` dari probe linear L6, dengan urutan label tetap. Terapkan pengurangan mean training dan normalisasi RMS seperti pada probe eksperimen. Logit disimpan untuk penggunaan mendatang. |

Proses audio mono 24 kHz dalam potongan 5 detik dan lakukan mean pooling sepanjang frame. Simpan sisa potongan dengan bobot durasi audio aslinya. Untuk sisa yang sangat pendek, ikuti aturan padding minimum model dari eksperimen. Potongan mentah menjadi data kerja selama ekstraksi. Snapshot eksperimen menyimpan sekitar 9,6 GB potongan mentah untuk 4.742 audio, sehingga penyimpanan produksi berfokus pada empat keluaran di tabel.

Deteksi bagian berulang dengan profil section yang direkam dalam eksperimen. Gabungkan interval dalam grup yang sama, lalu hitung mean per layer berbobot durasi. Pilih grup berdasarkan durasi gabungan terbesar sampai cakupan mencapai atau melewati 60%. Sertakan semua grup yang seri dengan grup terakhir terpilih. Normalisasi setiap vektor layer, kalikan dengan akar dari bobot normalisasi `0,25 / 0,25 / 0,50`, lalu gabungkan. Dengan 768 dimensi per layer, hasilnya 2.304 nilai per grup. Dot product vektor ini mereproduksi kombinasi cosine berbobot antarlayer.

**Presisi penyimpanan.** Hitung pooling, normalisasi, dan akumulasi skor dalam FP32. Kuantisasi hanya vektor section yang disimpan. Grup berisi 2.304 nilai memakai 4.608 byte dengan FP16 dan 9.216 byte dengan FP32, di luar interval dan overhead database. Simpan penanda tipe vektor agar codec dapat membaca kedua format. Bandingkan ranking dengan FP32 pada seed dan kandidat yang sama. Usulan kriteria pilot adalah rata-rata minimal 95% trek FP32 tetap muncul di top 25 FP16. Catat juga pergeseran posisi dan hasil pada kelompok sulit karena overlap saja dapat menutupi pertukaran di posisi teratas. Gunakan FP32 jika validasi FP16 belum memenuhi kriteria.

**Kelas vokal.** Chunk dengan skor sigmoid L7 `>= 0,60` memicu vokal. Hitung rasio `jumlah chunk pemicu / jumlah seluruh chunk yang dianalisis`. Sisa audio di akhir dihitung sebagai satu chunk, sedangkan padding minimum menjadi bagian dari chunk itu. Setiap chunk memiliki satu suara untuk klasifikasi ini.

| Rasio chunk pemicu | Kelas trek |
| --- | --- |
| Kurang dari 25% | `instrumental` |
| 25% sampai 40%, inklusif | `unknown` |
| Lebih dari 40% | `vocal` |

Tanpa chunk yang sah, kelasnya `unknown`. Bandingkan rasio sebelum pembulatan tampilan. Ambang `0,4439` di laporan adalah setelan eksperimen. V1 memakai `0,60` dan perlu diuji pada instrumental penuh, humming, vokal latar, serta vokal singkat. Jumlah chunk memungkinkan perubahan ambang 25% dan 40% tanpa inferensi ulang. Perubahan ambang skor per chunk memerlukan ekstraksi ulang karena ringkasan menyimpan hitungan untuk ambang yang dipakai saat itu. Valence, mood, dan bahasa vokal menjadi bahan riset lanjutan.

### Identitas, antrean, dan retensi

1. **Prioritaskan semua trek Collections.** Gunakan unduhan atau cache lengkap yang sudah diterbitkan oleh Media Storage. Trek tanpa audio lengkap tetap tercatat sebagai **Waiting for audio**. Pengguna dapat memilih **Download for analysis** untuk menyediakan audio sementara. Penjadwal reguler hanya mulai menganalisis audio yang sudah siap.
2. **Deduplikasi berdasarkan aset dan pipeline.** Identitas hasil adalah pasangan SHA-256 audio dan fingerprint pipeline. Fingerprint mencakup checkpoint MERT, preprocessing, profil deteksi bagian, versi probe, serta urutan label genre. Tautan per YouTube ID menyimpan hasil yang berlaku. Perubahan hash atau fingerprint menjadwalkan analisis baru. Edit judul, artis, atau album tidak menjadwalkan inferensi ulang.
3. **Analisis dengan satu worker latar untuk pilot.** Persistensikan status pekerjaan agar bisa dilanjutkan setelah restart. Penjadwal menjalankan job siap sesuai kebijakan pengguna dan batas sumber daya. Gunakan akses baca aset selama dibutuhkan, dengan pembatalan dan batas retry. Decode, inferensi, dan deteksi bagian berjalan di luar transaksi SQLite. Sebelum publikasi atomik, validasi ulang hash atau generasi aset, versi pipeline, dan kelayakan retensi agar pekerjaan lama tidak memublikasikan hasil kedaluwarsa.
4. **Pertahankan hasil Collections.** Selama trek masih di Collections, hasil dapat digunakan setelah Delete Download atau pembersihan cache. Aset pengganti dengan hash berbeda memicu pembaruan. Saat trek dimasukkan kembali ke Collections, gunakan kembali hasil yang masih berlaku.
5. **Ekstrak trek luar Collections yang sudah memiliki cache lengkap.** Cache yang masih ditulis atau audio yang baru diprebuffer belum memenuhi syarat. Simpan hasil selama **30 hari** sejak interaksi terakhir. Hitung playback yang benar-benar dimulai, termasuk lewat Radio, dan penambahan trek ke queue yang sengaja dilakukan pengguna. Jika belum ada interaksi, gunakan waktu pertama kali cache lengkap diterbitkan. Menghapus trek dari Collections langsung membuang hasil dan antrean ekstraksinya serta mengeluarkan trek dari rekomendasi lokal. Interaksi, cache baru, dan pemeriksaan manual hanya dapat mengantrekannya kembali setelah trek masuk Collections lagi. Pencarian, tayangan di Up Next, dan pemindaian latar tidak memperpanjang retensi. Cache yang sama dapat diproses ulang setelah hasil kedaluwarsa jika ada interaksi baru, trek masuk Collections, atau pengguna meminta pemeriksaan manual. Bersihkan tautan hasil kedaluwarsa secara bertahap dan hapus payload bersama ketika referensi terakhir habis. Retensi ini hanya berlaku pada hasil analisis. Masa simpan audio mengikuti kebijakan cache.

**Download for analysis.** Gunakan transport Downloads dan staging khusus milik Media Storage, dengan satu salinan sementara per YouTube ID. Tunggu transfer lengkap, validasi hash, lalu jalankan analisis. Simpan karakteristik dan hapus audio sementara setelah pekerjaan selesai, dibatalkan, atau gagal permanen. Bersihkan staging yang tertinggal setelah restart. Transfer ini tidak memublikasikan audio ke Downloads atau cache dan tidak mengubah ketersediaan offline trek. Jika cache atau unduhan biasa tersedia sebelum analisis dimulai, gunakan aset itu dan bersihkan salinan sementara. Hanya staging milik pekerjaan yang boleh dihapus oleh extractor. Terapkan pemeriksaan ruang disk dan kuota staging sebelum transfer, serta batasi jumlah audio sementara yang menunggu analisis.

Untuk pilot, gunakan batch kecil yang bisa dijeda atau dibatalkan sebelum membuka backfill katalog besar. Tampilkan alasan pekerjaan tertahan, status analisis, hasil tersedia, kebutuhan pembaruan, dan kegagalan. Pisahkan tabel karakteristik dan pekerjaan dari baris katalog yang dibaca oleh list UI. Baca blob section hanya untuk kandidat yang lolos filter dan seed.

### Pengisian dan pemeriksaan antrean

- **Pengisian awal saat fitur dirilis.** Setelah migrasi database, periksa semua trek Collections dan seluruh cache yang sudah lengkap satu kali per profil. Isi antrean dengan trek yang belum punya hasil yang berlaku. Job Collections tanpa audio masuk **Waiting for audio**. Cache lama di luar Collections yang baru pertama kali didaftarkan mendapat jendela awal 30 hari dari pengisian antrean. Pengisian antrean berjalan di latar walau toggle ekstraksi masih mati. Eksekusi mengikuti toggle ini dan transfer audio sementara tetap memerlukan tindakan pengguna.
- **Check extraction data.** Tombol ini memeriksa Collections dan cache lengkap untuk trek yang memenuhi syarat retensi, lalu langsung mengantrekan trek yang hasilnya belum tersedia atau perlu diperbarui. Periksa juga hasil yang masih tersimpan untuk trek di luar Collections, termasuk yang cache-nya sudah terhapus. Biarkan tanggal habis masa tenggang yang masih aktif. Jika tanggalnya kosong atau sudah lewat dan hasilnya masih tersimpan, set tanggal habis menjadi 30 hari dari saat diperiksa. Jika hasil sudah dibersihkan dan cache lengkap masih ada, permintaan manual dapat memulai ekstraksi ulang dengan jendela 30 hari dari saat diperiksa. Tampilkan jumlah job baru, job menunggu audio, dan masa tenggang yang diperbarui.
- **Perubahan setelah pengisian awal.** Perbarui pekerjaan untuk YouTube ID yang terdampak saat keanggotaan Collections atau aset audio berubah. Saat penjadwal terbangun, ambil job siap dari indeks antrean persisten. Jalankan pembersihan retensi dari indeks tanggal kedaluwarsa. Pemeriksaan seluruh sumber hanya dijalankan saat pengisian awal atau atas permintaan pengguna.

Jalankan pemeriksaan dalam batch dengan transaksi pendek dan cursor yang tersimpan agar bisa dilanjutkan setelah restart. Bandingkan identitas aset dan fingerprint melalui kolom terindeks. Gabungkan hasil pemeriksaan dengan perubahan katalog dan aset lewat upsert idempoten agar pengisian awal, pemeriksaan manual berulang, dan perubahan yang datang bersamaan menghasilkan satu job per trek dan versi yang berlaku. Validasi ulang status terkini sebelum menulis job atau memulihkan masa tenggang.

### Model dan runtime

Gunakan **ONNX Runtime** dengan graf **MERT-95M FP16** pada GPU yang lolos uji kompatibilitas. Ekspor keluaran L6–L10 yang dipakai v1. Untuk CPU, siapkan graf FP32 dari checkpoint yang sama dan jalankan fallback dengan batas thread CPU. Validasi kesetaraan output dan ranking terhadap referensi Python sebelum hasil dari kedua backend boleh dibandingkan dalam ruang embedding yang sama. Pooling dan penghitungan probe menggunakan FP32. Presisi penyimpanan embedding diuji tersendiri. [Presisi FP16 di ONNX Runtime](https://onnxruntime.ai/docs/performance/model-optimizations/float16.html) · [Execution providers](https://onnxruntime.ai/docs/execution-providers/)

Producer membaca PCM dari FFmpeg, menormalisasi chunk, dan menyiapkan FP16 ketika memakai CUDA. Worker inferensi mengambil batch berurutan. Kanal menampung satu batch siap dan memberi tekanan balik jika inferensi tertinggal. Audio dibaca per chunk dan pembatalan menghentikan decoder serta menyimpan checkpoint chunk yang selesai. Resume memakai urutan chunk tanpa celah dari awal audio dengan hash, profil, dan backend yang sama. Saat antrean masih siap, worker segera mengambil trek berikutnya setelah publikasi berhasil. Pemeriksaan baterai, suhu, dan cooldown tetap berlaku sebelum inferensi.

| Artefak di `MERT-95M-Analysis` | Keluaran |
| --- | --- |
| `models/MERT-95M-FP16/model.safetensors` | Hidden states L6–L10 untuk embedding section dan input probe. |
| `exploration/02. Music Emotion Analysis/outputs/deam_ridge_probe.npz` | Arousal dari probe DEAM L9. |
| `exploration/03. Instrumentalness/outputs/jamendo_vocal_probe.npz` | Skor vokal dari probe Jamendo L7. |
| `models/genre-probe-l6/model.safetensors` | Logit genre dari probe L6 dengan urutan label eksperimen. |

Checkpoint dan bobot probe tersedia. Ekspor graf ONNX, konversi bobot probe ke representasi produksi, dan uji paritas menjadi bagian M1. Catat hash artefak, opset, serta konfigurasi preprocessing untuk menghasilkan ulang paket. Uji Windows lebih dahulu dan pisahkan sesi inferensi dari thread UI serta playback. Untuk trek panjang, proses audio per potongan dan ukur penggunaan memori detektor section.

Backbone MERT dan hasil konversi ONNX memakai **CC BY-NC 4.0**. Head genre dari MTG-Jamendo memakai **CC BY-NC-SA 4.0**. Head arousal dari DEAM dan head vokal dari Jamendo Voice Detection memakai **Resonance Head License**, yang mengizinkan inferensi nonkomersial di rilis resmi Resonance. Manifest menyatakan lisensi tiap komponen dan paket memuat atribusi, asal data, serta catatan perubahan. Pastikan izin data latih mencakup distribusi publik bobot, khususnya ketentuan MTG-Jamendo untuk penggunaan di luar riset dan akademik nonkomersial. [Atribusi artefak](../tools/recommendation/licenses/ATTRIBUTION.txt) · [Resonance Head License](../tools/recommendation/licenses/RESONANCE-HEAD-LICENSE.txt) · [Ketentuan MTG-Jamendo](https://github.com/MTG/mtg-jamendo-dataset#license)

### Distribusi desktop dan mobile

Build desktop Windows dan Linux menyediakan Audio Feature Extractor setelah backend masing-masing lolos uji. Untuk rekomendasi lokal, build mobile, termasuk Android dan iOS, membawa mesin ranking dan penyimpanan karakteristik. Keluarkan kode extractor, dependensi runtime ONNX untuk MERT, bobot model, dan probe dari paket mobile pada waktu build. Tampilkan pengaturan rekomendasi seperti toggle **Enable Offline Recommendations** dan rentang arousal. Pengaturan, aksi, dan benchmark khusus ekstraksi tersedia di desktop.

Saat sinkronisasi tersedia, desktop menjadi sumber hasil ekstraksi untuk mobile. Sinkronkan data karakteristik berversi, termasuk YouTube ID, fingerprint pipeline, section embeddings, skor arousal, ringkasan vokal, dan logit genre. Ranking di mobile berjalan lokal setelah data kompatibel tersedia. Tampilkan status jika seed belum memiliki data kompatibel. Sinkronisasi sendiri menjadi milestone lanjutan.

## Dasar ranking audio dan Up Next

### Tahap 1 · Arousal dan kelas vokal

1. Ambil seed dengan arousal dan section embeddings yang valid. Usulan untuk pilot adalah kandidat dari Collections dan trek luar Collections yang hasilnya masih berlaku. Saat perangkat online, mode **Offline** dapat menyarankan kandidat yang audionya perlu di-stream. Saat perangkat offline, kandidat harus memiliki audio setempat yang dapat diputar.
2. Keluarkan seed, YouTube ID yang sudah berada di antrean aktif, dan saran yang baru disajikan dalam sesi. Lakukan deduplikasi per YouTube ID sebelum membatasi jumlah kandidat. Gunakan keluaran karakteristik dari ruang embedding yang kompatibel dengan seed.
3. Terapkan rentang arousal inklusif, dapat diatur, dengan default `[-1, +1]` relatif ke seed dan dibatasi skala `[1, 9]`. Contoh seed `5,8` menghasilkan rentang `4,8–6,8`. Jika kelas seed diketahui, kandidat harus punya kelas yang sama. Jika kelas seed `unknown`, jalankan filter arousal dan scoring section dengan kelas vokal terbuka.
4. Urutkan berdasarkan `abs(arousal kandidat - arousal seed)` dari jarak terkecil. Gunakan YouTube ID untuk memutus seri secara deterministik. Ambil paling banyak **500 kandidat**. Saat hasil melampaui batas, kandidat dengan jarak arousal terluar terpotong lebih dahulu.

Gunakan kueri rentang atas skor arousal untuk tahap ini. Aset hasil ekstraksi yang menunggu, kedaluwarsa, atau rusak tidak memenuhi syarat. Seed tanpa fitur yang dibutuhkan menghasilkan status jelas agar pengguna dapat memahami kenapa radio lokal belum tersedia.

### Tahap 2 · Kemiripan section

Untuk setiap kandidat, hitung dot product antarsemua pasangan grup section dari seed dan kandidat. Dari satu arah, ambil skor padanan terbaik untuk tiap grup lalu rata-ratakan dengan bobot durasi grup. Hitung arah sebaliknya dengan bobot dari trek pasangan. Skor akhir adalah rata-rata kedua arah. Satu grup dapat menjadi padanan terbaik beberapa grup.

```text
arah(A, B) = sum(durasi(a) × max_b(dot(a, b))) / sum(durasi(a))
skor(A, B) = (arah(A, B) + arah(B, A)) / 2
```

Gunakan skor section sebagai dasar scoring V2. Sajikan hingga **25 trek**. Hasil yang lebih pendek atau kosong tetap mengikuti rentang dan syarat kelas yang berlaku. [Scoring V2](#scoring)

### Siklus antrean

- **Batch awal.** Gunakan trek pertama yang benar-benar mulai diputar dari antrean baru sebagai seed. Publikasikan batch hanya jika masih cocok dengan generasi antrean, seed, dan pengaturan yang memintanya.
- **Konsumsi otomatis.** Ketika Playing Tracks selesai sesuai urutan atau siklus shuffle, ambil saran pertama jika repeat mati. Pindahkan saran ke ekor Playing Tracks dengan `queueEntryId` baru. Saran yang dipilih langsung juga berpindah ke ekor dan diputar, mengikuti perilaku queue yang sudah ada.
- **Koneksi saat transisi.** Playback memeriksa Media Storage saat perangkat offline dan melewati entri tanpa audio setempat. Pemilihan saran secara manual juga memeriksa audio sebelum menambahkan entri ke Playing Tracks. Jika koneksi putus dan batch yang dibentuk online habis sebelum satu pun sarannya diputar, Up Next mencoba satu batch dengan filter aset lokal dari acuan semula. Jika salah satu saran sudah diputar, batch lanjutan memakai acuan dari saran terakhir yang benar-benar diputar. [Pemilihan trek di Playback](../src/lib/playback/queue.svelte.ts)
- **Batch lanjutan.** Ketika semua saran batch sudah dikonsumsi atau tak lagi layak dan trek terakhir batch mendekati akhir, siapkan batch berikutnya dari trek terakhir batch yang benar-benar diputar. Jika saran terakhir gagal dimulai atau dilewati sebelum playback, gunakan trek terakhir di batch yang sempat diputar. Saran yang dipilih manual dapat dikonsumsi di luar urutan. Urutan playback aktual menentukan seed. Publikasikan batch berikutnya ketika batch lama sudah selesai diputar atau dilewati, dan periksa kembali duplikasi serta kelayakan sebelum konsumsi. Jika seluruh batch gagal diputar dan tidak ada percobaan ulang offline yang tersisa, akhiri siklus radio lokal.
- **Perubahan saat menunggu.** Ganti generasi request ketika antrean, seed, atau konfigurasi rekomendasi berubah. Serialisasikan refill per sesi dan buang hasil request yang sudah usang. Kekurangan kandidat, hasil kosong, atau kegagalan playback berulang tetap memiliki akhir yang jelas. Pengecualian saran terbaru disimpan sebagai bagian dari sesi queue.

Rentang dihitung ulang dari seed tiap batch. Ini menahan perubahan besar relatif terhadap seed terbaru dan masih memungkinkan energi bergeser dalam sesi panjang. Uji beberapa batch berurutan sebelum menambah batas terhadap seed awal sesi.

### Pemilihan sumber di Queue Drawer

- Letakkan pilihan dua posisi **Offline / Radio** di header Up Next, dengan **Radio** sebagai default awal. **Offline** meminta rekomendasi dari karakteristik musik yang tersedia di perangkat. **Radio** meminta saran dari YouTube Music.
- Ketika sumber berubah, batalkan request Up Next sebelumnya dan buang saran lama yang belum dikonsumsi. Tentukan batch untuk sumber baru dari trek yang sedang diputar, atau tunggu playback berikutnya jika belum ada seed. Pertahankan Playing Tracks, posisi, dan entri aktif. Abaikan hasil asinkron dari sumber sebelumnya, termasuk saat switch digunakan berulang kali.
- Saat rekomendasi offline dinonaktifkan dari Settings, posisi **Offline** tidak bisa dipilih dan UI menunjukkan cara mengaktifkannya. Jika sumber aktif dinonaktifkan, kembali ke **Radio**. Untuk hasil lokal kosong, usulannya adalah tampilkan alasan di Up Next dan biarkan pengguna memilih Radio.
- Mode **Offline** menghitung rekomendasi di perangkat dan tetap mengizinkan streaming saat perangkat online. Contohnya, karakteristik yang dipertahankan setelah Delete Download masih dapat menghasilkan saran yang diputar lewat streaming. Ketika perangkat offline, aturan ketersediaan Playback membatasi pemutaran ke audio setempat.
- Playback memeriksa kembali kelayakan saran lokal saat memulihkan sesi dan sebelum saran masuk Playing Tracks. Validasi menjaga urutan saran yang masih memenuhi syarat dan membuang kandidat yang dihapus, dikecualikan, kedaluwarsa, atau memakai karakteristik dari aset lama.

### Settings · Recommendation System

Sediakan subtab **Recommendation System** dengan label UI dalam bahasa Inggris. Simpan konfigurasi per profil. Pengaturan lanjutan akan bertambah seiring v2.

| Pengaturan | Perilaku |
| --- | --- |
| **Enable Offline Recommendations** | Default **off**. Mengaktifkan pilihan **Offline** di Queue Drawer dan mengatur ketersediaan [mix lokal di Home](#kontrol-mix-dan-antrean). Ranking dapat memakai karakteristik kompatibel yang sudah tersimpan, termasuk data sinkronisasi ketika fitur itu tersedia. Ranking tidak memuat MERT. |
| **Enable Audio Extraction** | Default **off**. Mengaktifkan worker dan penjadwal ekstraksi secara independen. Saat dimatikan, jeda job pada batas chunk, lepaskan sesi model, dan simpan antrean serta hasil yang masih berlaku. Pengguna juga dapat mengekstraksi data sebelum mengaktifkan rekomendasi. |
| **Arousal range** | Atur selisih bawah dan atas dari seed. Default `[-1, +1]`. Perubahan memicu ranking ulang tanpa analisis audio. |
| **Extraction schedule** | Setelah ekstraksi diaktifkan, gunakan **interval 1 jam** secara default. Pengguna dapat mengatur interval dalam menit atau jam, memilih jadwal tetap, atau mulai segera ketika minimal N job siap. |
| **Run now** | Mulai saat ekstraksi aktif dan ada minimal satu job siap, berapa pun ambang N atau waktu jadwal berikutnya. Jika worker sudah berjalan, gabungkan permintaan. Tetap patuhi batas sumber daya dan tampilkan alasan jika pekerjaan tertunda. |
| **Check extraction data** | Periksa Collections, cache lengkap, dan masa tenggang hasil yang masih tersimpan. Masukkan kekurangan langsung ke antrean, termasuk saat ekstraksi dijeda. |

Opsi **Enable Offline Recommendations** dan **Arousal range** berlaku di desktop dan mobile. Opsi ekstraksi, jadwal, pemeriksaan antrean, serta batas inferensi berlaku di build desktop yang menyertakan extractor.

Jadwal tetap mengikuti jam lokal. Interval menghitung jeda antarjalannya worker. Pemicu N menghitung job unik dengan audio lengkap yang siap diekstrak. Job yang menunggu audio atau jeda retry tidak ikut dihitung. Eksekusi yang tumpang tindih digabung dan worker mematuhi anggaran yang sama untuk ketiga mode.

Simpan waktu eksekusi berikutnya. Jika satu atau beberapa jadwal terlewat saat aplikasi ditutup atau perangkat tidur, jalankan satu eksekusi segera saat aplikasi dibuka kembali atau perangkat bangun. Jika tidak ada job siap, jadwalkan pemicu berikutnya. Aplikasi di tray tetap menjalankan jadwal selama proses aktif. Tampilkan jumlah job siap dan job menunggu audio secara terpisah. **Run now** memproses pekerjaan siap yang ada, termasuk antrean dengan satu job.

### Anggaran ekstraksi dan kondisi perangkat

| Pengaturan | Default | Perilaku |
| --- | --- | --- |
| **Concurrent Chunks** | **1** | Batas total chunk yang sedang diinferensi. Satu worker tetap mengendalikan urutan pekerjaan dan menggabungkan hasil sesuai urutan audio. |
| **Use GPU for extraction** | **Aktif** | Mengutamakan GPU NVIDIA dengan paket MERT CUDA untuk trek berikutnya dan benchmark. CPU dipakai saat dipilih pengguna atau saat CUDA belum siap. |
| **CPU Threads** | **4** | Batas pool inferensi saat CPU fallback. Beberapa chunk paralel berbagi batas ini. [Threading di ONNX Runtime](https://onnxruntime.ai/docs/performance/tune-performance/threading.html) |
| **Minimum Battery** | **50%** | Saat perangkat memakai baterai, mulai dan lanjutkan hanya pada level 50% atau lebih. Perangkat dengan daya eksternal atau tanpa baterai dapat berjalan dengan batas lainnya. |
| **Maximum Temperature** | **80 °C** | Hentikan penjadwalan chunk baru ketika sensor CPU atau GPU yang dipakai inferensi mencapai ambang. Simpan progres yang selesai. |
| **Cooldown on Max Temp** | **60 detik** | Tunggu minimal 60 detik setelah ekstraksi dijeda karena suhu. Lanjutkan setelah pembacaan turun di bawah ambang dan perangkat kembali memenuhi batas lain. |

Gunakan status termal OS jika perangkat hanya menyediakan tingkat tekanan termal. Jeda pada status berat dan tampilkan bahwa ambang numerik tidak dapat diverifikasi. Jika perangkat tidak memiliki pembacaan suhu maupun status termal OS, ganti pengaturan termal di Settings dengan dua pengaturan berikut.

| Pengaturan tanpa telemetri | Default | Perilaku |
| --- | --- | --- |
| **Max Inference Time** | **5 menit** | Batas durasi satu periode inferensi, dihitung sejak chunk pertama dimulai. Batas berlaku untuk worker secara keseluruhan, termasuk saat berganti trek dan saat beberapa chunk berjalan paralel. |
| **Inference Cooldown** | **1 menit** | Saat waktu habis, hentikan pengiriman chunk baru dan biarkan chunk aktif selesai. Mulai cooldown setelah chunk terakhir selesai, lalu lanjutkan dari progres sebelumnya jika masih ada job siap dan batas lain mengizinkan. |

Tampilkan status cooldown dan sisa waktunya. Ekstraksi terjadwal, **Run now**, dan benchmark mengikuti batas perangkat yang sama. Penggunaan **Run now** berulang tidak memulai ulang penghitung atau melewati cooldown. Selama playback dan transfer aktif, ukur dampak worker terhadap kelancaran dan jaga penggunaan memori serta ruang staging dalam anggaran.

### Benchmark konkurensi dan spesifikasi perangkat

Sediakan aksi **Benchmark Concurrent Chunks** dari Settings. Jalankan bergantian dengan ekstraksi terjadwal agar keduanya mematuhi anggaran yang sama. Gunakan fixture audio lokal yang sama dan pertahankan backend, CPU threads, batas daya, pengaturan suhu atau durasi inferensi, serta anggaran memori. Uji beberapa nilai **Concurrent Chunks** mulai dari 1, dengan rentang yang dibatasi oleh sumber daya dan dukungan backend. Muat model dan lakukan warm-up untuk tiap konfigurasi di luar pengukuran. Warm-up tetap memakai anggaran waktu inferensi pada perangkat tanpa telemetri. Ukur throughput steady-state sampai operasi CPU atau GPU benar-benar selesai, latensi p95 per chunk, serta peak RAM dan VRAM. Catat juga gangguan playback. Ukur sampel dalam periode inferensi aktif. Jika sampel terputus oleh jeda termal atau batas durasi, hentikan atau ulangi setelah cooldown dan tampilkan alasannya. Benchmark dapat dibatalkan. Usulkan nilai dengan throughput terbaik dalam batas yang dipilih dan pakai konkurensi lebih rendah jika hasilnya hampir sama. Pengguna menerapkan nilai dari hasil benchmark.

Pada build desktop dengan extractor, tampilkan spesifikasi minimum dan rekomendasi saat pengguna mengaktifkan **Offline Recommendations**, dengan keterangan bahwa tabel berlaku untuk analisis di perangkat. Tampilkan kembali saat pertama mengaktifkan **Audio Extraction** jika belum ditinjau. Gunakan hasil pilot per platform dan backend untuk mengisi nilai spesifikasi. Tawarkan **Use existing data** agar pengguna dapat mengaktifkan ranking tanpa memulai inferensi, termasuk ketika perangkat berada di bawah spesifikasi analisis.

| Komponen | Minimum | Recommended |
| --- | --- | --- |
| **CPU** | Arsitektur dan instruksi yang didukung runtime, dengan hasil uji satu chunk yang stabil pada jalur yang tersedia. | Kelas CPU teruji yang menjaga playback dan UI responsif saat analisis berjalan. Laporkan hasil jalur CPU fallback tersendiri. |
| **GPU** | GPU dan driver yang lulus uji execution provider, operasi FP16, dan paritas. GPU opsional pada perangkat dengan fallback CPU yang memenuhi syarat. | GPU yang lulus benchmark inferensi berkelanjutan dan playback simultan. |
| **RAM** | Kebutuhan terukur aplikasi, worker, model, decode, dan detektor section pada satu chunk dengan audio panjang. | Kapasitas yang memberi ruang untuk playback, Downloads, dan nilai konkurensi hasil benchmark. |
| **VRAM** | Kebutuhan terukur graf dan buffer satu chunk pada jalur GPU. Tampilkan **Not required** untuk jalur CPU. | Kebutuhan inferensi pada konkurensi rekomendasi dengan ruang untuk proses GPU lain. |

Benchmark PyTorch di folder eksperimen menggunakan RTX 4050 Laptop GPU 6 GB dan cuplikan audio 5 detik. Gunakan angka itu sebagai rujukan eksperimen. Publikasikan kelas perangkat serta angka RAM dan VRAM berdasarkan pengukuran ONNX pada aplikasi desktop terpasang. Ukur waktu ranking dan RAM di mobile dengan fixture hasil ekstraksi yang kompatibel.

## V2 · Statistik listening dan retensi

Implementasi berjalan bertahap melalui proyeksi Events Log, verifikasi backup dan retensi, personalisasi Up Next, lalu pelaporan statistik. **Settings → Events Log** menampilkan angka global. Menu **Listening statistics** pada trek menampilkan angka untuk YouTube ID terkait. Kedua tampilan memakai jendela 7 hari, 30 hari, dan seumur hidup.

Worker menyimpan satu backup agregat terverifikasi di `data/listening-aggregates.backup.db` dan menggantinya setelah salinan baru berhasil dibuka serta dipulihkan ke database sementara. Retensi menunggu verifikasi ini dan berjalan otomatis dalam batch. Basis data baru mengembalikan halaman bebas secara inkremental. Basis data lama menggunakan ulang halaman bebas sehingga upgrade tidak perlu menyalin ulang seluruh file di perangkat pengguna. Hari laporan ditentukan dari zona waktu perangkat saat proyeksi awal sesi dan disimpan agar bucket lama tetap stabil jika zona waktu berubah.

Semakin tua data, semakin ringkas bentuk penyimpanannya.

| Lapisan | Retensi | Isi dan kegunaan |
| --- | --- | --- |
| Full raw events | 90 hari | Baris Events Log dan kelompok aksi untuk debugging, recent history, pemrosesan ulang dalam jendela yang tersedia, serta sinkronisasi mendatang. Umur dihitung dari waktu kejadian UTC. |
| Daily Aggregated Track Statistics | 18 bulan kalender | `track_stats_daily`, satu baris per tanggal laporan dan YouTube ID yang memiliki aktivitas. Dipakai untuk rekomendasi serta statistik 7 dan 30 hari. |
| Global Aggregated Track Statistics | Tanpa batas waktu | `track_stats_lifetime`, satu baris per YouTube ID. Menyimpan total historis per trek. Statistik seumur hidup seluruh katalog dihitung dari tabel ini. |

### Struktur Aggregation Engine

Aggregation Engine adalah worker native yang membaca event yang sudah dipublikasikan di `events.db`. Ia memiliki tabel agregasi dan menyediakan pembacaan statistik untuk sekumpulan YouTube ID. Catalogue tetap memiliki status favorit dan Collections. Recommendation Engine menggabungkan statistik, status Catalogue, karakteristik audio, dan konteks antrean saat membentuk batch Up Next.

| Tabel di `events.db` | Kunci | Isi |
| --- | --- | --- |
| `track_stats_daily` | `report_day`, `youtube_id` | Penghitung per trek per hari, total `listened_ms`, dan `last_played_at` dalam UTC. Buat baris hanya untuk tanggal dengan aktivitas. |
| `track_stats_lifetime` | `youtube_id` | Penghitung dan waktu dengar kumulatif per trek, serta `last_played_at`. |
| `playback_session_state` | `playback_session_id` | YouTube ID, waktu dan tanggal mulai, akhir dan skip yang efektif, serta kontribusi yang sudah diterapkan. Pertahankan sesi terbuka sampai diselesaikan atau dipulihkan. Bersihkan sesi selesai setelah jendela koreksi dan replay berakhir. |
| Ringkasan preferensi | `youtube_id` serta `playlist_id` untuk transisi playlist | Tiga hasil sesi mulai yang sudah ditutup, sepuluh `queueId` terakhir yang memuat trek beserta asalnya, dan transisi keanggotaan terakhir untuk setiap sinyal decay. Simpan identitas dan waktu yang diperlukan untuk deduplikasi, koreksi, dan Undo. |
| `aggregation_state` | Nama agregasi | Cursor `last_processed_sequence`, versi definisi metrik, dan status pengisian awal. |

Statistik harian menyediakan jendela 7 dan 30 hari, termasuk hari ini. Ambil statistik dan ringkasan kandidat dengan pembacaan kelompok per batch Up Next. Hitung rasio dari jumlah pembilang dan penyebut pada jendela yang sama. Total global dijumlahkan dari tabel seumur hidup. Simpan penghitung dasar, lalu hitung rasio dan skor saat dibutuhkan. Ringkasan sesi dan antrean berukuran tetap per trek dan bertahan ketika raw events kedaluwarsa. Transisi yang meluruh dapat dibersihkan setelah jendela 90 hari. Catalogue memiliki status eksplisit dikeluarkan dari Collections serta preferensi **Don't recommend this track**. Sertakan ringkasan dan preferensi ini dalam backup v2.

### Semantik listening

- `playback_start` yang berhasil menambah satu `play_starts` dan memperbarui `last_played_at` dengan waktu mulai yang terbaru. `playback_end` menambah `listened_ms` dari `playedMs` pada satu akhir sesi efektif. Pause, buffering, dan seek tetap berada dalam sesi yang sama. Kandidat yang gagal sebelum audio mulai hanya masuk diagnostik selama raw event tersedia.
- Simpan `natural_completions`, `manual_skips`, dan `failed_sessions` secara terpisah. Untuk statistik, `playback_skip` dengan alasan `manual_next` dan `playback_end` dari transisi yang sama memberi paling banyak satu skip per sesi. Penyebut `evaluable_sessions` mencakup sesi yang selesai secara alami atau dilewati dengan `manual_next`. Pergantian lewat pemilihan trek lain, gangguan sumber, dan penghentian aplikasi tidak menambah penyebut. Akhir hasil pemulihan checkpoint dapat menambah waktu dengar estimasi dan tidak menambah rasio selesai atau skip. Sinyal preferensi dari Next memakai ambang waktu dengar tersendiri.
- Gunakan kalender zona waktu laporan profil. Seluruh kontribusi satu sesi, termasuk sesi lintas tengah malam, masuk ke tanggal mulai. Tanggal yang sudah dipadatkan mempertahankan kalender saat penghitungan.
- Statistik memakai YouTube ID sebagai kunci logis dan mencakup trek di dalam maupun di luar Collections. Jumlah trek unik dalam periode dihitung dari baris dengan aktivitas yang relevan. Riwayat harian dan jumlah hari aktif tersedia dalam jendela retensi harian.

### Agregasi, penghapusan, dan pemulihan

1. Migrasikan `events.sequence` ke `INTEGER PRIMARY KEY AUTOINCREMENT` sebelum retensi aktif. Pertahankan nomor event yang sudah ada. Cursor harus tetap bisa membaca event baru setelah tabel raw dibersihkan, termasuk jika semua baris lama terhapus. [Dokumentasi SQLite](https://www.sqlite.org/autoinc.html)
2. Worker membaca event baru menurut `sequence` dalam batch kecil di luar thread UI. `actionId` dipakai untuk audit, dan `playbackSessionId` menghubungkan awal, akhir, dan skip. Untuk event terlambat dalam jendela koreksi, hitung delta dari kontribusi sesi lama ke kontribusi efektif terbaru. Simpan status sesi, agregat harian, agregat seumur hidup, ringkasan preferensi, dan cursor dalam satu transaksi singkat. Jika tabel harian untuk tanggal itu sudah melewati retensi, kontribusinya hanya masuk ke agregat seumur hidup.
3. Saat rilis, proses riwayat lama hingga cursor mencapai batas event yang diambil pada awal pengisian. Verifikasi total agregat terhadap input pada cakupan yang sama. Siapkan backup konsisten yang mencakup agregat harian dan seumur hidup, cursor, status pencocokan sesi, ringkasan, dan preferensi. Validasi bahwa backup bisa dipulihkan ke database sementara dengan versi, cursor, dan total yang sesuai. Catat keberhasilan verifikasi secara persisten. Jika pemeriksaan gagal, tahan penghapusan dan laporkan status agar pemeriksaan dapat diulang.
4. Aktifkan penghapusan otomatis segera setelah verifikasi pengisian dan pemulihan backup lulus. Hapus raw event yang melewati 90 hari setelah cursor melewatinya. Bersihkan kelompok aksi kosong dan perbarui hitungan kelompok yang hanya tersisa sebagian. Hapus baris harian yang melewati 18 bulan setelah memastikan kontribusi seumur hidup sudah commit. Jalankan penghapusan dalam batch kecil di worker. Pantau halaman SQLite dan ukuran WAL agar ruang yang sudah dibebaskan bisa digunakan ulang tanpa kompaksi berat saat playback.
5. Pemrosesan ulang hanya mencakup data mentah yang masih disimpan. Perubahan definisi metrik harus diberi versi atau berlaku prospektif. Data historis yang telah dipadatkan hanya tersedia dalam agregat. Sinkronisasi nantinya perlu identitas dan cursor per sumber. Tetapkan aturan perangkat yang tertinggal lebih dari 90 hari sebelum mengaktifkan sync. Replay event yang sudah kedaluwarsa tidak boleh menambah statistik lagi.

Uji pengisian awal, deduplikasi, skip dan akhir pada sesi yang sama, repeat, sesi lintas tengah malam, akhir sesi terlambat, pemulihan checkpoint, serta gangguan di antara commit dan pembersihan. Uji bahwa kegagalan verifikasi menahan penghapusan dan keberhasilan memulainya otomatis, termasuk setelah restart. Uji kedua batas retensi dan penulisan event setelah seluruh log dibersihkan. Verifikasi bahwa pemulihan backup dan penghapusan raw events serta baris harian kedaluwarsa mempertahankan total seumur hidup.

### Scoring

V2 memakai filter arousal, kelas vokal, ketersediaan audio, dan pengecualian antrean. Hitung kemiripan audio untuk hingga 500 kandidat yang lolos dan terapkan personalisasi sebelum memilih 25 saran. Behavioral Track Graph dan pembelajaran preferensi dari interaksi dengan section audio keluar dari cakupan.

Gunakan kemiripan audio sebagai dasar dan personalisasi sebagai pengali terbatas. Kemiripan section berasal dari dot product vektor ternormalisasi dan dapat bernilai negatif. Petakan rentangnya secara tetap ke `[0, 1]` agar penalti selalu menurunkan skor. Urutan kemiripan audio tetap sama saat penyesuaian dan variasi bernilai nol.

```text
embedding_similarity = (clamp(section_similarity, -1, 1) + 1) / 2
adjustment = clamp(catalogue_adjustment + listening_adjustment + context_adjustment, -0.10, 0.10)
ranking_score = embedding_similarity × (1 + adjustment)
up_next_score = ranking_score + batch_jitter
```

Batasi total penyesuaian ke **±10%** untuk pilot. Kemiripan `0,80` dengan penyesuaian `+5%` menghasilkan `0,84` sebelum jitter. Dengan penyesuaian `−5%`, hasilnya `0,76`. Persentase berikut adalah kontribusi aditif terhadap `adjustment`. Skor akhir dipakai untuk pengurutan dan dapat melebihi `1`.

#### Nilai awal pilot · Catalogue

| Sinyal | Tetap | Perubahan terakhir dan waktu paruh |
| --- | --- | --- |
| Collections | `+1,0%` saat menjadi anggota, `−2,0%` setelah penghapusan eksplisit, `0%` di luar Collections secara default | Tambah `+1,2%`, hapus `−1,2%`. Waktu paruh 14 hari. |
| Favorites | `+2,0%` saat favorit, `0%` saat tidak aktif | Tambah `+1,8%`, hapus `−1,8%`. Waktu paruh 14 hari. |
| Playlist | Maksimum `+1,0%` dengan diminishing return. Rumus `0.01 × (1 − 2^−n)` dengan `n` jumlah playlist unik aktif. | Tambah `+0,6%`, hapus `−0,6%` per playlist. Waktu paruh 7 hari. Jumlah kontribusi decay playlist dibatasi ke `±1,2%`. |
| **Don't recommend this track** | Filter tegas per YouTube ID untuk Up Next lokal, tersedia lewat menu trek di luar Collections. Pengguna dapat membatalkannya. Pencarian dan putar manual tetap tersedia. | Tanpa decay. |

Untuk perubahan katalog, `kontribusi = nilai_awal × 2^(−umur_hari / waktu_paruh_hari)`. Gunakan waktu kejadian dalam UTC, lalu jadikan kontribusi nol saat umurnya mencapai 90 hari. Simpan transisi efektif terakhir per jenis keanggotaan dan `playlistId`. Add lalu remove pada playlist yang sama mengganti kontribusi positif dengan negatif. Batasi jumlah seluruh sinyal Catalogue ke **±7%** sebelum menjumlahkannya dengan sinyal lain.

Setiap perubahan tetap tercatat sendiri. Menghapus trek favorit dari Collections dapat memicu `collection_remove`, `favorite_remove`, dan beberapa `playlist_remove` dengan satu `actionId`. Terapkan setiap perubahan, termasuk cascade yang benar-benar mengubah keanggotaan, dan deduplikasi lewat identitas event. Batas kelompok mengendalikan skor akhirnya. Undo memulihkan status serta transisi efektif sebelumnya sejauh masih dalam jendela decay. Undo perlu merujuk aksi yang dibalik agar pemulihan tidak menghasilkan bonus penambahan baru atau menimpa aksi independen yang lebih baru. Penambahan kembali secara eksplisit menghapus penanda dikeluarkan dari Collections. Bootstrap dan restore baseline mengisi status tetap tanpa membuat sinyal baru masuk. [Kontrak Events History](EVENTS_HISTORY.md)

#### Nilai awal pilot · Listening dan konteks

| Sinyal | Default dan perlakuan |
| --- | --- |
| Putar terbaru dengan diminishing return | Maksimum `+2,0%`. Sesi memenuhi ambang jika waktu dengar mencapai `min(30 detik, 40% durasi)`, atau 30 detik jika durasi belum diketahui. Hitung `p` sebagai jumlah sesi yang memenuhi syarat dalam 30 hari laporan, dengan bobot harian `2^(−umur_hari / 7)`. Bonus `0.02 × (1 − 2^(−p / 3))`. Satu sesi baru memberi sekitar `+0,41%` dan tiga sesi baru memberi `+1,0%`. Akhir estimasi dan sesi gagal tidak menyumbang bonus ini. |
| Jarang atau belum diputar | Maksimum `+1,0%`, mulai setelah 14 hari sejak pemutaran terakhir. Untuk trek yang belum diputar, gunakan usia keanggotaan Collections. Pakai tanggal pertama kali keanggotaan tercatat jika tanggal tambah tidak diketahui. Trek luar Collections yang belum diputar memberi nol. Bonus `0.01 × (1 − 2^(−max(0, umur_hari − 14) / 14))`, sehingga pada hari ke-28 nilainya `+0,5%`. Hanya untuk kandidat dalam selisih `0,03` dari kemiripan audio terbaik di batch yang memenuhi syarat, tanpa penanda penghapusan. Sinyal negatif dari sesi terakhir yang dapat dinilai menahan bonus ini. |
| Tiga sesi terakhir | `+1,0%` per selesai alami. Next memberi `−1,0%`, `0%`, atau `+1,0%` sesuai waktu dengar. Rentang gabungan `−3,0%` sampai `+3,0%`. Ambil maksimal tiga sesi yang benar-benar mulai dan sudah ditutup, berdasarkan waktu mulai dan sequence untuk memutus seri. Sesi error, ditutup, atau dipulihkan memberi nol dan tetap menempati slot. Sampel tunggal otomatis punya pengaruh terbatas. |
| Sepuluh antrean terakhir yang memuat trek | Per `queueId` unik, `+0,30%` untuk penambahan trek eksplisit, `+0,15%` untuk saran Up Next yang dipilih langsung, `+0,05%` untuk saran yang dikonsumsi otomatis dan mencapai ambang dengar. Penambahan sebagai bagian dari playlist atau batch memberi `0%`. Jika satu trek muncul beberapa kali dalam antrean yang sama, gunakan kontribusi tertinggi yang berlaku. Dengan sepuluh antrean, batasnya `+3,0%`. Pemulihan entri lewat Undo mengembalikan kontribusi sebelumnya. |
| Cooldown setelah diputar | `−2,5%` saat baru diputar, berkurang linear hingga nol setelah 24 jam. Pengecualian v1 untuk antrean aktif dan saran terbaru tetap berlaku. Cooldown memengaruhi trek yang masih lolos pengecualian tersebut. |

Simpan jumlah sesi yang mencapai ambang dengar per hari untuk bonus putar terbaru. Jendela 7 dan 30 hari tetap bisa dipakai untuk pelaporan dan evaluasi. Default scoring menggunakan satu jendela 30 hari berbobot sehingga bukti yang sama tidak dihitung lagi lewat komponen 7 hari terpisah. Urutkan sepuluh antrean unik berdasarkan waktu terakhir trek masuk ke masing-masing antrean, lalu gunakan `sequence` untuk memutus seri. Rapikan kontrak `queue_add` sebelum mengaktifkan sinyal antrean. `source: up_next` saat ini dipakai untuk pemilihan manual dan konsumsi otomatis. Simpan pemicu yang stabil beserta konteks penambahan trek tunggal atau kelompok. Next pada ujung antrean yang membuat aplikasi memilih saran tetap dihitung sebagai konsumsi otomatis. Gunakan `queueEntryId` untuk menghubungkan konsumsi dengan sesi dengarnya. Event lama tanpa rincian yang diperlukan memberi kontribusi antrean nol saat pengisian awal. [Kontrak event antrean](EVENTS_HISTORY.md#playback-dan-antrean)

#### Sinyal dari tombol Next

Untuk sesi yang diakhiri lewat `manual_next`, gunakan `playedMs` dari `playback_end` efektif dan durasi trek yang diketahui dalam sesi. `playedMs` mengukur waktu yang benar-benar didengar. Lompatan seek, pause, dan buffering tidak menambahnya. Raw event tetap tercatat sebagai skip apa pun hasil scoring-nya.

| Waktu dengar saat Next ditekan | Kontribusi ke sinyal tiga sesi terakhir |
| --- | --- |
| Mencapai **80% durasi** | `+1,0%`. Periksa kondisi ini lebih dahulu. |
| Mencapai **1 menit atau 50% durasi**, mana yang lebih cepat | `0%` hingga mencapai batas positif. |
| Di bawah kedua batas netral | `−1,0%`. |

Jika durasi belum tersedia, gunakan 1 menit sebagai ambang netral dan tunggu durasi valid untuk menentukan bonus 80%. Waktu dengar yang hilang atau berasal dari estimasi pemulihan memberi nol. Contoh untuk trek berdurasi 90 detik, Next memberi nol mulai detik ke-45 dan positif mulai detik ke-72. Untuk trek berdurasi 5 menit, batasnya 1 menit dan 4 menit.

#### Variasi batch Up Next

Tambahkan jitter **±0,005 poin skor** hanya saat membentuk batch. Turunkan satu nilai pseudorandom stabil per kandidat dari ID batch dan YouTube ID. Jitter diterapkan setelah filter kelayakan dan scoring, sebelum mengambil 25 saran. Dua kandidat dengan selisih skor lebih dari `0,010` tidak dapat bertukar urutan karena jitter. Jika skor akhir tepat sama, gunakan skor sebelum jitter, kemiripan audio, jarak arousal, lalu YouTube ID. Pertahankan batch yang sudah dipublikasikan dan gunakan ID batch yang sama untuk retry permintaan. Refill mendapat ID baru. [Referensi re-ranking](https://developers.google.com/machine-learning/recommendation/overview/types#re-ranking)

#### Evaluasi default

Bandingkan kemiripan audio tanpa penyesuaian, multiplier saja, dan multiplier dengan jitter dari seed dan kandidat yang sama dalam benchmark. Catat kemiripan, kontribusi tiap sinyal dan pembatasnya, jitter, serta pergeseran ranking. Periksa hasil untuk histori kosong, satu sesi, autoplay yang belum sempat didengar, pembatalan aksi, dan batas waktu decay. Uji batas inklusif Next untuk 50%, 60 detik, dan 80%, termasuk durasi yang belum diketahui dan seek yang melompati batas posisi. Uji bahwa retry stabil dan semua filter tetap berlaku saat jitter aktif. Bobot pilot dapat disetel setelah evaluasi.

### Transisi ke ranking V2 saja

Gunakan V2 sejak batch baru pertama pada profil baru maupun profil lama. Hapus pilihan **Offline ranking** beserta pengaturan `rankingVersion` dari frontend, IPC, dan jalur pengambilan keputusan backend. Terima pengaturan lama yang masih memuat `rankingVersion: "v1"` saat upgrade, lalu abaikan field itu ketika membaca konfigurasi dan hilangkan saat berikutnya konfigurasi disimpan. Pertahankan pengaturan rekomendasi lainnya, karakteristik audio, dan histori. Toggle rekomendasi lokal tetap mengatur apakah fitur dapat digunakan.

Agregasi tetap berjalan di latar belakang. Ketika histori kosong, belum terverifikasi, atau sementara gagal dibaca, jalankan rumus V2 dengan `adjustment = 0` dan variasi netral. Ketika snapshot terverifikasi tersedia, gunakan sinyal personalisasi pada batch baru. Batch Up Next yang sudah dipublikasikan dan Playing Tracks tetap berjalan. Mode **Radio** tetap mengambil rekomendasi YouTube Music. Uji migrasi profil dengan pengaturan lama, startup tanpa histori, kegagalan baca agregat, pemulihan sinyal pada refill berikutnya, dan persistensi batch lama setelah restart.

## Home · Rekomendasi dan insight harian

**Status** · H1–H4 terimplementasi. Home membantu pengguna kembali mendengarkan, menemukan kembali isi Collections, dan memulai mix personal. Home menyusun pilihan lintas sesi, sedangkan Up Next menjaga transisi dari antrean aktif. Membuka Home tidak mengubah playback atau antrean.

### Susunan halaman

| Bagian | Isi dan pemilihan | Tahap |
| --- | --- | --- |
| **Jump back in** | Beberapa trek dari Recents. Playlist yang dipin tersedia sebagai pintasan. Kontrol untuk melanjutkan sesi dan posisi yang tersimpan ada di player bar. Urutan playlist yang baru diputar menunggu identitas playlist sumber yang dapat dibuktikan dari sesi. | H1 |
| **On Repeat** | Trek dengan `qualified_plays > 0` pada setidaknya dua hari laporan dalam tujuh tanggal terakhir, termasuk hari ini. Satu hari memberi paling banyak satu suara per trek. Urutkan jumlah hari tersebut, lalu beri prioritas pada bukti pilihan disengaja yang dapat dikaitkan ke sesi memenuhi syarat. Pecahkan seri dengan pemutaran terakhir dan YouTube ID. | H1 |
| **Rediscover Your Collection** | Favorit aktif dan trek Collections yang pernah punya sesi memenuhi syarat, dengan prioritas untuk yang sudah lama tidak didengar. Ambang awal pilot 30 hari sejak terakhir diputar. Pilihan dapat mencakup trek Collections yang belum pernah diputar dan ditambahkan lewat aksi pengguna setidaknya 14 hari lalu. Sajikan alasan singkat, misalnya *Not played in 6 weeks* atau *Saved, never played*. | H1 |
| **Because You Played…** | Satu atau dua mix masing-masing hingga 25 trek, bersumber dari seed berbeda dengan histori dengar yang kuat. Tampilkan alasan dari seed yang benar-benar dipakai. Pemilihan kartu membuka daftar trek dan [aksi Playback](#kontrol-mix-dan-antrean). | H2 |
| **Mix bertema** | Hingga tiga mix dari kelompok trek acuan dengan karakter audio yang berbeda satu sama lain. Genre dan mood dari riwayat dengar memberi tema. Kedekatan section embedding dengan trek acuan menjadi syarat masuk. Gunakan ruang mix Home yang sama dengan Because You Played… untuk menghindari daftar berulang. | H4 |
| **Your Listening This Week** | Kartu ringkas di bawah pilihan putar. Tampilkan waktu dengar, jumlah trek dengan waktu dengar tercatat, dan hari aktif. Minggu yang dipakai adalah minggu kalender lokal mulai Senin. Bandingkan hari yang sudah selesai dengan hari yang sama pada minggu sebelumnya. Hari ini bisa masuk total sementara, dengan periode pembanding yang dijelaskan di detail. Tambahkan tren genre dan mood setelah data cukup. | H1 untuk angka dasar dan H3 untuk tren |

Jika data masih sedikit, tampilkan **Recently Added** dan pintasan playlist yang dipin jika tersedia. Profil baru dapat langsung menuju **Explore**. Sembunyikan bagian tanpa kandidat yang layak. Muat hingga enam pilihan per bagian sederhana pada tampilan awal. Gunakan kontrol Playback, menu trek, dan daftar responsif yang sudah ada untuk aksi lanjutan. Label UI memakai bahasa Inggris.

### Sumber data dan semantik

- **Events Log** menyediakan aktivitas dan waktu dengar dari `track_stats_daily` serta riwayat kumulatif dari `track_stats_lifetime`. Hitung hari aktif dari hari dengan `listened_ms > 0`. Hitung trek unik dari YouTube ID dengan `listened_ms > 0` pada jendela yang sama. Tetap gunakan hari laporan dari proyeksi yang sudah ada, termasuk aturan sesi lintas tengah malam. Angka perbandingan hanya muncul jika kedua periode tersedia. Bila periode sebelumnya bernilai nol, tampilkan nilai periode kini tanpa persentase perubahan.
- **Playback** memiliki checkpoint untuk Resume. Gunakan `playbackSessionId` untuk menghubungkan start dengan akhir sesi, dan `queueEntryId` bersama `queueId` untuk mengaitkan konteks penambahan yang relevan. `actionId` menyatukan efek satu aksi pengguna untuk audit. Saat sumber pemutaran langsung, repeat, grup, atau autoplay belum dapat dibuktikan dari data yang tersedia, hitung kontribusi sesuai agregat tanpa bonus intent. Ringkasan antrean per trek sendiri tidak membuktikan bahwa suatu entri diputar. [Kontrak Events History](EVENTS_HISTORY.md#playback-dan-antrean)
- **Catalogue** memiliki metadata, keanggotaan aktif, favorit, playlist, dan penanda penghapusan eksplisit. `collection_add` dapat muncul akibat aksi lain. Gunakan origin dan `actionId` untuk membedakan aksi individual, perubahan kelompok, bootstrap, dan Undo. Waktu bootstrap atau restore tidak dipakai sebagai tanggal penambahan yang diketahui. Untuk **Rediscover**, status aktif Catalogue menentukan kelayakan saat ini. Gunakan tanggal penambahan hanya jika sumbernya dapat dipastikan.
- `qualified_plays` menjawab apakah sesi mencapai durasi dengar minimum yang sudah dipakai V2. Sinyal preferensi dari **Next** tetap dihitung dengan aturan V2 terpisah. Skip akibat offline atau sumber gagal, serta akhir estimasi, tidak memberi penalti selera. Waktu dengar hasil checkpoint yang sudah masuk agregat tetap bisa berkontribusi pada angka total. [Semantik listening](#semantik-listening) · [Ambang Next](#sinyal-dari-tombol-next)

### Genre dan mood

Gunakan `feature_tags` berversi dari karakteristik aktif. **Primary** menandai label yang aktif selama sedikitnya 70% durasi. **Secondary** mencakup 30% hingga kurang dari 70%. Tier tetap berasal dari ekstraksi. [Aturan ekstraksi genre dan mood](../tools/recommendation/README.md)

| Keadaan per kategori | Pemilihan mix | Insight listening |
| --- | --- | --- |
| Ada Primary | Bisa menjadi lagu utama untuk tema yang sesuai. | Primary memberi bobot `1,0` dan Secondary memberi `0,8` untuk setiap label. |
| Hanya ada Secondary | Bisa melengkapi mix bertema dan menyumbang tema jika label yang sama didukung oleh minimal dua acuan. | Tiap label Secondary memberi bobot `0,8`. |
| Ekstraksi selesai tanpa tag atau tag belum tersedia | Mix berbasis kemiripan tetap bisa memakai trek jika embedding tersedia. On Repeat dan Rediscover tetap memakai histori serta Catalogue. | Waktu dengar ikut total dan perhitungan cakupan, tanpa label. Bedakan ekstraksi selesai kosong dengan ekstraksi atau versi tag yang belum tersedia. |

Hitung genre dan mood secara terpisah. Untuk setiap label, bagi jumlah waktu dengar yang dikali bobot label dengan seluruh waktu dengar bertag pada kategori itu. Trek dapat menyumbang ke beberapa label sekaligus, sehingga persentase label dapat berjumlah lebih dari 100%. Cakupan yang ditampilkan di Home membagi waktu dengar bertag dengan seluruh waktu dengar minggu itu. Tag mencirikan seluruh trek. Agregat ini mengaitkan waktu dengar ke label trek dan tidak mengukur bagian audio mana yang sempat didengar. Mood menjelaskan audio yang diputar.

Jika ada data bertag, tampilkan label teratas dan tambahkan label berikutnya jika skornya di atas 50%, hingga tiga label. Jika skornya seri, urutkan menurut nama. Sembunyikan kategori tanpa data bertag. Hitung dari karakteristik aktif saat kartu dibuat sehingga perubahan yang timbul karena pengisian tag atau retensi dapat dijelaskan lewat cakupannya.

### Mix, stabilitas, dan akses audio

1. Pilih seed berdasarkan sesi dengar bermakna dan pilihan disengaja yang bisa diverifikasi. Mulai dari tujuh hari terakhir dan perluas hingga 30 hari jika pilihan yang layak masih kurang. Pilih seed yang berbeda satu sama lain agar mix tidak terlalu serupa. Jika hanya satu seed cukup kuat, tampilkan satu mix.
2. Gunakan shortlist berbatas arousal dan kelas vokal serta kemiripan section embedding. Pakai batas kandidat dan scoring V2 yang sama dengan Up Next selama pilot, dengan seed serta konteks khusus Home. H2 memakai preferensi rekomendasi lokal yang sudah ada. [Filter kandidat](#tahap-1--arousal-dan-kelas-vokal) · [Scoring V2](#scoring)
3. Kandidat dapat berasal dari Collections atau karakteristik di luar Collections yang masih aktif dalam retensinya. Untuk bagian rekomendasi, hormati **Don’t recommend this track** dan keluarkan trek yang secara eksplisit dilepas dari Collections sampai pengguna menambahkannya kembali. Recents tetap mencerminkan riwayat. Saat perangkat offline, pilih hanya aset yang bisa dibaca dari download atau cache penuh. Saat online, hasil ranking lokal boleh diputar lewat stream.
4. Tetapkan urutan usulan dengan tanggal laporan dan identitas mix yang stabil, dengan variasi kecil antarhari. Sisihkan trek yang sedang diputar dan beri prioritas pada pilihan untuk diputar ulang saat deduplikasi YouTube ID antarbagian pada tampilan awal. Saat ada perubahan Catalogue, blokir rekomendasi, atau aset hilang, singkirkan pilihan yang sudah tidak layak tanpa mengacak pilihan lain. Perubahan progres playback biasa tidak memicu ranking ulang.

### Kontrol mix dan antrean

**Because You Played…** dan mix bertema tersedia ketika **Enable Offline Recommendations** aktif. Jika dimatikan saat ranking berlangsung, batalkan pekerjaan bila memungkinkan dan abaikan hasil yang masih tiba. Sembunyikan mix serta pertahankan antrean yang sudah dibuat. Bagian Home dari histori, Playback, dan Catalogue tetap tersedia sesuai datanya.

| Aksi | Perilaku |
| --- | --- |
| Buka kartu mix | Tampilkan daftar trek mix. |
| **Play Mix** | Ganti antrean dengan mix dan langsung mulai putar. Ikuti perilaku **Play Playlist**, termasuk mulai dari trek pertama saat shuffle mati dan memilih secara acak saat shuffle aktif. |
| **Queue Next** | Sisipkan seluruh mix dalam urutan tampil tepat setelah entri aktif. |
| **Queue Last** | Tambahkan seluruh mix dalam urutan tampil di ujung antrean. |

**Queue Next** dan **Queue Last** mempertahankan trek yang sedang diputar. Jika tidak ada antrean atau entri aktif sebagai acuan, gunakan perilaku Playback yang sama dengan aksi playlist. Validasi kembali kelayakan trek pada ketiga aksi, termasuk ketersediaan audio saat perangkat offline. Jika seluruh trek menjadi tidak layak, pertahankan antrean dan tampilkan alasan singkat.

### Komposisi mix

- Keluarkan trek acuan dari daftar putar mix yang memakai acuan itu. Acuan tetap bisa ditampilkan sebagai alasan atau muncul di bagian Home lain. Deduplikasi berdasarkan YouTube ID dan hash audio saat tersedia.
- Setelah filter audio dan ranking V2, beri prioritas pada trek yang belum pernah diputar atau sudah lama tidak diputar jika kemiripan embedding dan skor sebelum jitter sama-sama dekat. Untuk setiap posisi, bandingkan kandidat dengan hasil terbaik yang masih tersisa agar rentang toleransi tidak melebar lewat perbandingan berantai. Tentukan toleransi melalui uji dengar. Trek yang baru diputar tetap boleh terpilih dan mengikuti cooldown V2 yang sudah ada. Panjang mix mengikuti jumlah kandidat layak tanpa kuota discovery tetap.
- Gunakan `play_starts = 0` dari histori kumulatif yang dapat dipercaya untuk mengidentifikasi trek yang belum pernah diputar. Gunakan `last_played_at` untuk trek yang sudah lama tidak diputar, dengan ambang awal pilot 30 hari seperti pada **Rediscover Your Collection**. Jika histori belum bisa memastikan statusnya, biarkan prioritasnya netral. Mulai memutar lagu sudah membuatnya dikenal untuk aturan ini, meskipun sesinya belum mencapai `qualified_plays`.

### Mix hibrida dari tag dan kemiripan audio

**H4** memperluas mix H2. Setiap mix mewakili satu kelompok trek yang baru dinikmati pengguna. Mulai dari kelompok kecil, dengan bobot yang dapat dijelaskan dan diukur pada katalog nyata.

1. **Pilih trek acuan.** Mulai dari tujuh hari terakhir. Jika terbentuk kurang dari dua kelompok, evaluasi ulang acuan dari 30 hari dan gunakan hasilnya bila jumlah kelompok setidaknya sama. Urutkan berdasarkan hari dengan sesi dengar memenuhi syarat, beri bobot lebih besar pada hari terbaru, dan pakai bukti pilihan langsung saat tersedia. Batasi kontribusi pengulangan per hari. Ambil maksimal 24 acuan dengan section embedding yang kompatibel setelah memilih perwakilan terbaik untuk setiap hash audio. Pilot membentuk hingga tiga kelompok yang masing-masing punya maksimal tiga acuan, dan mengizinkan kelompok satu trek ketika trek itu memenuhi syarat pada setidaknya dua hari berbeda.
2. **Kelompokkan acuan yang dekat.** Proses trek dari bobot dengar tertinggi. Gabungkan trek hanya jika kemiripan section-nya memenuhi ambang terhadap setiap acuan yang sudah ada dan aturan arousal serta kelas vokalnya kompatibel. Ini menjaga kelompok tetap rapat ketika satu trek kebetulan mirip dengan dua kelompok berbeda. Jika trek mirip dengan beberapa kelompok, pilih kelompok dengan kemiripan rata-rata tertinggi. Abaikan calon kelompok baru yang terlalu mirip dengan kelompok yang sudah mewakili histori tersebut. Gunakan bobot dengar kelompok dan perbedaan akustik antarkelompok untuk menentukan mix yang ditampilkan.
3. **Tentukan tema dari bukti yang didengar pengguna.** Hitung dukungan tiap tag dari bobot dengar acuannya. Primary berbobot `1,0` dan Secondary `0,8`. Gunakan paling banyak satu mood dan dua genre. Sebuah label tema perlu sedikitnya satu acuan dengan Primary atau dua acuan dengan Secondary. Jika dua mood teratas seri, abaikan mood dan gunakan genre yang memenuhi syarat. Pakai nama yang lebih umum atau *Because You Played…* saat bukti untuk menamai mix terlalu tipis.
4. **Saring kandidat dengan audio.** Gunakan filter Catalogue, Media Storage, versi karakteristik, arousal, dan vokal yang sudah ada. Ambil kandidat dari rentang tiap acuan dalam kuota bersama paling banyak 500 trek unik per mix. Sebarkan kuota antaracuan supaya satu rentang tidak memenuhi semuanya. Kandidat wajib mencapai ambang kemiripan minimum dengan setidaknya satu acuan yang lolos filter. Kalibrasi ambang pada pasangan trek yang dinilai cocok dan kurang cocok dalam ruang embedding aktif. Kandidat yang hanya cocok tag tidak lolos. Tampilkan daftar lebih pendek jika kandidat yang layak sedikit.
5. **Urutkan kandidat yang lolos.** Gabungkan kemiripan terhadap acuan terbaik dengan rata-rata kemiripan seluruh acuan yang dibobot menurut histori. Tambahkan preferensi V2 dan bonus tag kecil. Ini mempertahankan kedekatan dengan satu lagu yang disukai dan mengutamakan kandidat yang cocok dengan karakter kelompok secara keseluruhan. Trek tanpa Primary tetap bisa lolos. Trek tanpa tag menerima bonus tema nol. Tampilkan nama bertema hanya jika dukungan rata-rata untuk setiap label di judul mencapai dua pertiga. Hitung Primary sebagai `1`, Secondary sebagai `0,8`, dan label yang absen sebagai `0`. Jika judul gabungan terlalu lemah, sederhanakan judul atau tampilkan mix berbasis acuan.

```text
embedding_mix = 0.65 × kemiripan_terbaik + 0.35 × rata_rata_berbobot_acuan
tag_fit = dukungan label tema pada kandidat, dinormalisasi ke [0, 1]
skor_mix = embedding_mix × (1 + adjustment_v2 + 0.04 × tag_fit) + jitter
```

Pakai skor kemiripan section yang dipetakan ke `[0, 1]` seperti pada V2. `kemiripan_terbaik` hanya memakai acuan yang lolos filter untuk kandidat itu. `tag_fit` menghitung fraksi bobot label tema yang didukung kandidat, dengan kredit penuh untuk Primary dan `0,8` untuk Secondary. Bobot `65/35`, bonus maksimum `4%`, dan syarat dua pertiga adalah nilai awal pilot. Terapkan bonus serta jitter sesudah pemeriksaan ambang audio. Urutkan dan beri variasi kecil secara stabil sepanjang hari, dengan aturan [komposisi mix](#komposisi-mix) yang sama seperti H2. Kurangi hasil berulang antarmix dengan menempatkan trek di mix yang kecocokannya paling kuat.

Pilot memakai kemiripan minimum `0,80` untuk kandidat, `0,90` antaracuan dalam satu kelompok, dan `0,94` untuk menyaring kelompok baru yang tumpang tindih. Discovery hanya mendahului kandidat teratas yang tersisa bila selisih kemiripan dan selisih skor sebelum jitter masing-masing paling besar `0,015`. Kalibrasi ambang ini memakai uji dengar pada katalog nyata.

| Contoh trek yang didengarkan | Contoh keluaran jika tag dan embedding mendukung |
| --- | --- |
| Kano – aitoai dan Haruka Shimotsuki – Melody Line | **Melancholic Pop Rock** bila kedua trek cukup dekat untuk menjadi satu kelompok dan label pada judul didukung hasil. Jika acuan berbeda secara akustik, masing-masing bisa menghasilkan mix terpisah. |
| Minato Aqua – 未だ、青い | **Energetic Mix**, **Happy Mix**, atau **Uplifting Mix** tergantung dukungan tag berbobot dari trek yang didengarkan. Jika hanya satu trek yang jadi acuan dengan beberapa mood setara, judul dapat menyebut acuan itu. |
| Akie 秋绘 – 致川流的无名诗 | **Dark Folk**, **Dark Pop**, atau **Melancholic Pop Folk** jika karakteristik acuan dan trek lain yang biasa didengar dalam kelompok itu mendukung labelnya. Gunakan huruf asli pada judul lagu yang dirender. |

Contoh tersebut adalah skenario evaluasi. Gunakan tag hasil ekstraksi dan bukti listening dari profil uji saat menguji nama serta kelayakan hasil. Bandingkan daftar berbasis embedding saja dengan daftar hibrida pada acuan dan kandidat yang sama. Ukur tingkat kecocokan tema, jarak embedding ke acuan, hasil yang sama antarmix, dan waktu ranking. Sertakan pasangan bertag sama yang terdengar jauh, dua acuan yang dekat, acuan kelompok berbeda, satu trek dengan beberapa mood setara, kandidat Secondary, serta kandidat tanpa tag.

### Alur baca dan performa

Home meminta hasil ringkas secara asinkron. Catalogue, Media Storage, Playback, Events Log, dan Recommendation tetap memiliki data serta aturan domain masing-masing. Kueri agregat memakai rentang tanggal terindeks dan batas hasil. Ranking membaca proyeksi Events Log melalui lampiran SQLite hanya-baca. Acuan dan kandidat berbagi snapshot histori dalam satu permintaan mix. Ranking membaca sinyal personalisasi untuk seluruh kandidat unik dalam satu batch dan memakai ulang tag kandidat saat menentukan nama mix. Pembacaan tiap database memakai snapshotnya sendiri. Aksi Play memvalidasi kembali hasil yang mungkin berubah setelah Home dirender. Pemuatan Home memakai data lokal yang sudah ada tanpa memulai inferensi, download, atau permintaan radio YouTube.

Tampilkan Recents dan pintasan Catalogue terlebih dahulu. Muat agregat dan ranking yang lebih berat secara terpisah. Simpan urutan hasil ranking untuk navigasi kembali. Home menerapkan deduplikasi tampilan terhadap trek aktif dan pilihan yang lebih diutamakan setiap kali pilihan itu berubah. Abaikan respons yang masih tertunda saat pengguna kembali ke konfigurasi mix yang sudah tersimpan. Jika hasil ranking kosong atau semua trek tersimpan kehilangan kelayakan, coba ranking ulang dengan jeda minimal satu menit dari pembacaan sebelumnya. Ketika agregat belum siap atau pembacaannya gagal, bagian yang bergantung pada statistik menunggu sementara pilihan dari Catalogue dan Playback tetap tersedia.

### Milestone Home dan penerimaan

| Tahap | Hasil dan pemeriksaan |
| --- | --- |
| **H1 · Home dari histori dan Catalogue** | Jump back in, On Repeat, Rediscover, dan kartu statistik dasar. Uji unit untuk urutan deterministik, ambang hari, repeat pada satu hari, aksi massal, Undo, serta dua periode mingguan. Uji integrasi IPC dan UI untuk resume, profil baru, histori sedikit, agregat belum siap, koneksi offline, dan navigasi selama pemutaran. |
| **H2 · Mix personal** | Because You Played… dan pemutaran mix lewat Playback. Uji toggle sebelum dan selama ranking, kestabilan bagian Home lain, buka kartu, Play Mix dengan dan tanpa shuffle, Queue Next dan Queue Last dengan antrean aktif maupun kosong, serta kandidat yang kehilangan kelayakan setelah mix tampil. Uji V2 dengan histori siap atau netral, deduplikasi, pengecualian acuan, dan prioritas trek baru atau lama tidak diputar terhadap trek dengan skor dekat maupun jauh. Bandingkan mix kemiripan audio saja dengan mix V2 lewat uji dengar. Catat kelayakan transisi, relevansi alasan, dan pengulangan hasil antarmix. |
| **H3 · Insight genre dan mood** | Kartu tren dengan pembobotan Primary dan Secondary serta cakupan per kategori. Uji tag yang tumpang tindih, seri, ambang tambahan label 50%, batas tiga label, dan versi tag yang tidak kompatibel. |
| **H4 · Mix hibrida** | Setelah H2, bentuk mix dari beberapa kelompok acuan dan pilih nama yang didukung tag. Uji pembatasan kemiripan sebelum bonus, tema yang tidak cukup bukti, hasil pendek, deduplikasi antarmix, dan Play saat offline. Kalibrasi skor dengan uji dengar dan ukur performa pada paling banyak tiga mix dalam satu refresh Home. |

Benchmark H1 dan H2 pada aplikasi Windows dengan profil uji berisi 100.000 trek sintetis dan riwayat padat. Catat p50/p95 waktu hingga kartu pertama bisa dipakai, latensi IPC, dan aktivitas UI selama agregasi atau ekstraksi berlangsung. Bandingkan cold start dengan kunjungan ulang, dan pastikan membuka Home atau mengganti tab tidak menunggu ranking. Uji keyboard serta tampilan pada 320, 375, 768, 1024, dan 1920 px.

Pada 16 Desember 2026, build Windows terpasang lewat NSIS menampilkan tiga mix dan tren genre dari profil terisolasi berisi 100.000 trek, 1.800 karakteristik audio sintetis, dan 16.800 baris agregat harian. Lima peluncuran memakai profil WebView2 yang sudah pernah dibuka. Dengan lima sampel, p95 *nearest rank* sama dengan sampel tertinggi.

| Pengukuran | p50 | p95 |
| --- | ---: | ---: |
| Peluncuran hingga kartu trek pertama terlihat | 484 ms | 882 ms |
| Kembali dari Explore hingga kartu Home tampil | 163 ms | 184 ms |
| IPC `home_catalogue` | 71 ms | 76 ms |
| IPC `home_listening` | 136 ms | 185 ms |
| IPC `home_mixes` | 250 ms | 282 ms |
| IPC `home_taste` | 13 ms | 18 ms |

Probe WebView2 tidak mencatat *long task* selama urutan pengukuran ini. Peluncuran perdana profil WebView2 memakai executable build yang sama dan mencapai kartu pertama dalam 2,88 detik. Benchmark mengukur proyeksi yang sudah terisi. Pengukuran saat ekstraksi audio aktif dan kalibrasi hasil dengan uji dengar tetap menjadi bagian penerimaan pilot. Pengujian browser terpisah memeriksa keyboard, ketiga aksi antrean, revalidasi trek, dan lima lebar layar.

### Pengembangan berikutnya

Pola per jam atau hari kerja dapat memakai proyeksi ringkas tambahan jika ada kasus penggunaan yang jelas. Agregat harian saat ini tidak menyimpan jam. Retensi raw event 90 hari, agregat harian 18 bulan, dan total seumur hidup tetap berlaku. Behavioral Track Graph dan scoring per section berdasarkan interaksi tidak diperlukan untuk tahap Home ini.

Ukuran keberhasilan saat ini mencakup pemeriksaan relevansi, waktu dengar setelah pilihan yang dapat dikaitkan, dan perubahan keanggotaan yang tercatat. Untuk menghitung rasio rekomendasi Home yang dipilih, tahap berikutnya perlu mencatat kartu yang benar-benar terlihat dan mengaitkan pemilihan dengan bagian, ID mix, YouTube ID, serta aksi Playback. Definisikan kontrak dan retensinya sebelum menambah event. Membuka Home, melihat kartu, atau memulai pekerjaan latar belakang tidak dihitung sebagai playback atau sinyal preferensi.

## Milestone dan kriteria selesai

| Milestone | Status | Hasil yang dapat diverifikasi |
| --- | --- | --- |
| **M1 · Reproduksi pipeline** | Paritas awal lulus di Windows | Paket ONNX FP16 CUDA dan FP32 CPU beserta ketiga probe dapat dibuat ulang. Kedua backend lulus enam sampel paritas dengan referensi Python. [Perintah dan toleransi](../tools/recommendation/README.md) |
| **M2 · Penyimpanan, worker, dan pengaturan** | Terimplementasi | Penyimpanan dan antrean SQLite mencakup deduplikasi, pemulihan job, pergantian aset, retensi 30 hari, dan pekerjaan staging. **Run now**, jadwal, dan pengaturan batas sumber daya tersedia pada desktop yang memiliki paket model. Uji dengan perubahan daya dan termal pada perangkat fisik masih diperlukan. |
| **M3 · Mesin ranking** | Terimplementasi | Pengujian mencakup batas arousal, kelas vokal termasuk ambang 60%, 25%, dan 40%, kelompok kompatibel, cap 500, top 25, pengecualian, seri, dan aset offline yang hilang. Perbandingan presisi FP16/FP32 dicatat di bawah. |
| **M4 · Integrasi Up Next** | Terimplementasi | Mode Offline dan Radio terhubung ke queue. Pengujian mencakup hasil request yang kedaluwarsa, repeat dan shuffle, pilihan manual, filter koneksi, dan refill dari saran terakhir yang diputar. |
| **M5 · Pilot dan penerimaan v1** | Pilot installer Windows CPU lulus | Paket model dipasang melalui NSIS, enam trek dianalisis lewat Settings, dan Up Next memutar pilihan saat offline. Uji dengar terstruktur, beban panjang, dan validasi perangkat lain masih menjadi bagian penerimaan. |
| **V2 · Agregasi dan personalisasi** | Terimplementasi | Uji database mencakup migrasi, koreksi sesi, backup yang bisa dibuka dan dipulihkan, serta retensi otomatis. Uji Up Next mencakup stabilitas retry. Penilaian dengar dengan katalog nyata masih perlu dilakukan sebelum mengubah bobot pilot. |
| **V2 · Penghapusan pilihan ranking lama** | Terimplementasi | Preferensi lama dapat dibaca saat upgrade. Ranking baru menggunakan sinyal netral sampai histori terverifikasi tersedia. Pengujian mencakup pemuatan pengaturan lama, batch V2, dan pemulihan Up Next. [Transisi ke ranking V2 saja](#transisi-ke-ranking-v2-saja) |

### Hasil M1 di Windows

Verifikasi menggunakan Intel Core i7-13650HX, RTX 4050 Laptop 6 GB, ONNX Runtime 1.23.2, dan empat thread CPU. Enam sampel mencakup audio 1 detik, sisa 17 sampel dengan padding hingga 400, batch dua chunk dengan sisa berdurasi variabel, audio sintetis 3 menit, satu cuplikan FMA, dan satu trek DEAM sepanjang 7:29. Kedua backend menghasilkan kelas vokal dan interval section yang sama dengan referensi FP16 PyTorch, termasuk delapan grup terpilih pada trek DEAM.

| Metrik | GPU FP16 | CPU FP32 |
| --- | ---: | ---: |
| Pembuatan sesi ONNX | 0,45 dtk | 0,51 dtk |
| Decode trek DEAM | 0,59 dtk | 0,59 dtk |
| Preprocessing dan inferensi trek DEAM setelah warm-up | 1,20 dtk | 30,02 dtk |
| Puncak RAM proses verifikasi saat fase ONNX | 1.291 MiB | 1.177 MiB |
| Kenaikan VRAM seluruh perangkat dari baseline | 612 MiB | — |
| Cosine terendah antarembedding chunk | 0,999992 | 0,999990 |
| Cosine terendah dari pencocokan section dua arah | 0,999999 | 0,999995 |
| Selisih maksimum arousal | 0,00194 | 0,00146 |
| Selisih maksimum probabilitas vokal chunk | 0,00074 | 0,00052 |
| Selisih maksimum logit genre | 0,00628 | 0,01182 |

Verifikasi M1 memakai algoritme section eksperimen dengan embedding dari ONNX dan PyTorch. Validasi Linux masih diperlukan untuk distribusi extractor di platform tersebut.

### Presisi penyimpanan pada M3

Pada sampel acak terulang dari 4.742 trek eksperimen, 64 seed dibandingkan dengan 255 kandidat yang sama per seed. Rata-rata overlap top 25 adalah **99,94%** dengan minimum **96%**. Hasil peringkat pertama sama pada **63 dari 64** seed, dan pergeseran terbesar di antara hasil bersama adalah **dua posisi**. FP16 mengurangi ukuran vektor dari **7.354.368 menjadi 3.677.184 byte**. Hasil ini memenuhi ambang 95%, sehingga ekstraksi baru menyimpan section dalam FP16 dan ranking tetap melakukan akumulasi dalam FP32. Pengujian menggunakan kumpulan kandidat tetap untuk mengisolasi dampak presisi. [Cara menjalankan uji presisi](../tools/recommendation/README.md#section-vector-storage-precision)

### Pilot installer Windows pada M5

Pilot NSIS memakai identitas aplikasi, profil SQLite, dan profil WebView2 terisolasi. Pengujian pada i7-13650HX dengan sekitar 20 GiB RAM menggunakan runtime CPU FP32, empat thread, dan enam WAV sintetis dengan total durasi 72 detik. **Run now** menyelesaikan keenam pekerjaan setelah Cancel. Pengujian menggunakan IPC asli dan memilih saran dari Up Next dengan koneksi yang disimulasikan offline. [Perintah instalasi dan pengujian](../tools/recommendation/README.md#desktop-package-and-installed-pilot)

| Metrik | Hasil |
| --- | ---: |
| Startup sampai navigasi terlihat | 1,67 dtk |
| Ekstraksi 72 detik audio dari Run now sampai hasil tersimpan | 25,63 dtk |
| Ranking IPC pada fixture pilot, p50 dan p95 dari 25 kueri | 11,0 dan 13,8 ms |
| Navigasi ke Collections saat benchmark dimulai | 251 ms |
| Memori privat pada satu sampel saat ekstraksi, seluruh 10 proses pilot | 647 MiB |
| Working set seluruh 10 proses pada sampel yang sama, termasuk halaman bersama | 988 MiB |
| Satu chunk per batch, throughput dan latensi p95 setelah warm-up | 2,24 chunk/dtk dan 501 ms |
| Dua chunk per batch, throughput dan latensi p95 setelah warm-up | 1,50 chunk/dtk dan 1.477 ms |
| Puncak working set proses inferensi yang disampel pada batch 1 dan 2 | 592 dan 695 MiB |

Benchmark mengecualikan pemuatan model dan warm-up tiap ukuran batch. Satu chunk per batch menjadi hasil pilihan pada host CPU ini. Paket NSIS pilot berukuran 394 MiB dan resource rekomendasi terpasang sekitar 322 MiB. Fixture audio memakai sekitar 1,1 MiB. Pengukuran ini mencakup satu host dan satu sesi pendek. Spesifikasi pada UI masih berupa acuan pilot. Installer CUDA, distribusi Linux, dan artefak native Android/iOS masih perlu divalidasi pada target masing-masing. Uji browser Android dan iOS sudah memverifikasi bahwa pengaturan ranking tersedia tanpa memanggil worker ekstraksi.

Build native debug Windows dengan paket CUDA mengekstrak enam klip yang sama lewat CUDA FP16 pada NVIDIA GeForce RTX 4050 Laptop GPU. Benchmark memilih dua chunk per batch dengan throughput sekitar 36 chunk per detik. Pengujian menggunakan profil terisolasi dan dependensi CUDA dari lingkungan eksperimen lokal. Saat dependensi CUDA dikeluarkan dari PATH, aplikasi menampilkan status fallback dan menyelesaikan ekstraksi serta benchmark dengan CPU FP32. [Cara menjalankan pilot CUDA](../tools/recommendation/README.md#desktop-package-and-installed-pilot)

Uji perbandingan pipeline dengan satu chunk per batch memakai enam klip sintetis berdurasi 12 detik. Median jeda antar hasil turun dari 2,37 detik menjadi 0,26 detik. Pada satu klip tiga menit, waktu dari observasi chunk pertama hingga publikasi turun dari sekitar 1,94 detik menjadi 0,97 detik. Total waktu tetap mencakup inisialisasi model dan dapat bervariasi antarrun.

### Pengujian penerimaan lanjutan

**Uji dengar.** Buat panel seed dari Collections yang mencakup CJK, cover dan versi asli, vokal dan instrumental, genre yang jarang, audio panjang, dan medley. Nilai transisi energi, kecocokan vokal, serta kemiripan musik dengan penilaian dengar yang dibutakan terhadap metode. Simpan keluaran kandidat, penilaian, dan konfigurasi supaya perubahan dapat dibandingkan. Eksperimen sebelumnya menyimpan empat query pembanding dengan rating dengar yang belum terisi. Angka overlap di sana menunjukkan bahwa pilihan representasi mengubah ranking, sementara kualitas transisi dan ranking di katalog Resonance masih perlu diukur.

**Benchmark aplikasi.** Ukur waktu ekstraksi per menit audio, waktu query kandidat dan ranking p50/p95, peak RAM/VRAM, ukuran payload per trek, serta buffering atau gangguan playback ketika worker aktif. Laporkan startup model secara terpisah dari throughput benchmark konkurensi. Uji katalog besar, kombinasi Download dan playback, dan lagu berjam-jam bila ada di sampel. Batasi volume fixture dan staging selama pengujian serta simulasikan disk penuh melalui batas ruang yang dapat dikonfigurasi untuk tes.

**Verifikasi dan diagnosis.** Gunakan unit test untuk preprocessing, validasi hasil, klasifikasi, dan ranking. Integration test mencakup publikasi aset, retensi, dan alur Up Next dari sumber hingga playback. Untuk pilot, simpan keluaran diagnostik per query dengan seed, fingerprint, jumlah kandidat setelah tiap filter, serta skor dan padanan section untuk hasil teratas. Setiap perubahan implementasi mengikuti commit atomik.

**Uji pengisian antrean pada M2.** Gunakan katalog sintetis besar dan cache dengan kombinasi aset lengkap dan parsial. Verifikasi pengisian awal saat ekstraksi mati, percobaan ulang setelah restart, pemeriksaan manual berulang saat job berjalan, dan perubahan keanggotaan atau cache selama pemeriksaan. Uji hasil luar Collections dengan masa tenggang aktif, kedaluwarsa, dan kosong. Periksa bahwa penjadwal hanya membaca job siap dan pembersihan hanya membaca entri yang sudah jatuh tempo.

**Uji paket mobile.** Periksa artefak build agar paket mobile hanya membawa komponen rekomendasi yang diperlukan. Verifikasi bahwa Settings tidak menampilkan kontrol inferensi. Uji ranking lokal dengan fixture hasil desktop yang kompatibel dan status Up Next ketika fitur trek belum tersedia. Uji transport sinkronisasi pada milestone sinkronisasi.

## Keputusan yang masih perlu dikunci untuk v1

- Sumber kandidat default saat rilis dan cakupan pengecualian saran terbaru. Pilot memakai Collections dan hasil sementara yang masih berlaku untuk mengukur dampaknya terhadap variasi dan ketersediaan kandidat.
- Execution provider yang layak per platform, cara menyediakan paket model kepada pengguna, ketentuan distribusi bobot probe, spesifikasi perangkat, serta hasil paritas FP16 dari pilot.

## Rujukan

- `D:\Documents\Project\MERT-95M-Analysis\result-analysis.md` memuat spesifikasi eksperimen untuk preprocessing, section detector, probe, scoring, dan benchmark awal. Repositori eksperimen bersebelahan dengan Resonance di workspace pengembangan.
- [Arsitektur Resonance yang berlaku](ARCHITECTURE.md) dan [progres pemisahan modul](ARCHITECTURE_TRANSITION.md).
