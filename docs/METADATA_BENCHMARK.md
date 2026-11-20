# Benchmark ekstraksi metadata

[Korpus awal](../tests/fixtures/metadata-benchmark.json) berisi 10 ID YouTube dengan anotasi manual dan tautan bukti. Kasusnya mencakup dua versi NEVER, versi asli, Midnight, dan instrumental Kirameki Rider, rilis awal GHOST, cover Kanade, serta judul multibahasa. Anotasi artis dapat menandai daftar yang masih parsial agar kredit yang belum diperiksa tidak dihitung sebagai kesalahan. Korpus ini berfokus pada regresi yang sudah diketahui dan masih di bawah target 50–100 rekaman.

## Menjalankan benchmark

Siapkan `TAVILY_API_KEY` dan `OPENROUTER_API_KEY` di `.env` atau environment. Perintah berikut memakai API berbayar dan pipeline backend yang sama dengan aplikasi. Laporan hanya berisi data benchmark publik, pemakaian API, dan hasil ekstraksi. Gunakan path baru untuk setiap percobaan.

```powershell
$report = Join-Path $env:TEMP ('resonance-metadata-' + [guid]::NewGuid() + '.json')
npm run benchmark:metadata:live -- $report
npm run benchmark:metadata -- $report
```

Konfigurasi default mengikuti aplikasi. `RESONANCE_METADATA_BENCHMARK_MODEL`, `RESONANCE_METADATA_BENCHMARK_PROVIDER`, dan `RESONANCE_METADATA_BENCHMARK_REASONING` dapat dipakai untuk menetapkan konfigurasi percobaan. Gunakan ID provider persis seperti yang dikirim aplikasi ke OpenRouter.

## Membaca hasil

- Precision dan recall artis dihitung lagi dengan peran sebagai bagian dari jawaban. Alias yang sudah dianotasi diterima sebagai identitas yang sama.
- Judul, versi, nama dan tipe rilis, tahun, status cover, dan status instrumental punya tiga ukuran. Akurasi memakai seluruh anotasi sebagai pembagi. Cakupan mengukur seberapa sering field diisi. Akurasi saat terisi mengukur seberapa sering nilai yang diisi benar.
- Daftar kesalahan mencatat kegagalan API dan perbedaan metadata per ID. Gunakan bukti per nilai dan URL sumber di laporan mentah untuk membedakan sumber yang hilang, respons model yang tidak valid, dan bukti yang belum cukup.

## Percobaan awal

GLM 5.3 Flash di Relace menyelesaikan 4 dari 10 ekstraksi. Enam permintaan berakhir dengan HTTP 429. Pada video resmi NEVER, hasilnya memuat kedua vokalis yang dinilai, tetapi masih membawa billing video ke judul. Ling 3.0 Flash di Novita dengan reasoning default menyelesaikan 2 dari 10 karena 8 respons terpotong. Metadata rilis masih menjadi gap utama pada hasil yang berhasil. [Video resmi NEVER](https://www.youtube.com/watch?v=CKCgoEGiUEg)

Dengan pipeline yang memisahkan bukti per rekaman dan memulihkan kredit eksplisit, Ling 3.0 Flash di Novita dengan reasoning dimatikan menyelesaikan 4 dari 10 ekstraksi. Lima respons gagal validasi JSON dan satu ekstraksi tidak menghasilkan klaim berbukti. Enam dari 11 kredit artis yang dianotasi ditemukan dengan peran yang benar, termasuk lima vokalis Kirameki Rider versi asli. Empat judul yang diisi sesuai anotasi. Tahun benar pada satu dari tujuh rekaman yang memiliki anotasi tahun, sedangkan nama dan tipe rilis masih kosong pada semua kasus yang dinilai. Sampel ini terlalu kecil untuk membandingkan model. [Halaman rilis Kirameki Rider](https://hololive.hololivepro.com/en/music/%E3%82%AD%E3%83%A9%E3%83%A1%E3%82%AD%E3%83%A9%E3%82%A4%E3%83%80%E3%83%BC%E2%98%86-2/)
