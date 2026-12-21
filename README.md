# Resonance

> [!WARNING]
> **Resonance masih dalam tahap pengembangan.** Fitur dapat berubah dan gangguan masih mungkin terjadi. Sebelum memperbarui aplikasi, simpan salinan katalog melalui **Settings → Storage & Sync → Export catalogue**.

Resonance adalah pemutar musik untuk YouTube dan YouTube Music. Cari lagu dan artis, susun koleksi dan playlist, lalu simpan audio yang ingin Anda dengarkan tanpa internet.

## Unduh dan instal

**Windows x64** adalah target rilis utama. Installer dan catatan versi akan tersedia di [GitHub Releases](https://github.com/acvirya/resonance/releases). **Android ARM64** masih dalam pengujian pada perangkat fisik. Lihat [status pilot Android](docs/ANDROID_PILOT.md) atau [panduan menjalankan dari kode sumber](docs/DEVELOPMENT.md#menjalankan-di-windows) untuk mencoba build pengembangan.

Pencarian dan streaming memerlukan internet. Anda bisa mulai mendengarkan tanpa akun YouTube atau API key.

## Mulai mendengarkan

1. Buka **Explore** untuk mencari lagu atau artis. Anda juga bisa menempelkan tautan video YouTube.
2. Putar lagu langsung, atau klik kanan dan pilih **Add to collections** untuk menyimpannya. Koleksi, favorit, dan playlist ada di **Library**.
3. Pilih **Download** jika ingin memutar lagu tanpa internet. Buka **Library → Downloads** untuk menemukan lagu yang sudah diunduh atau memeriksa progres unduhan.

## Fitur utama

- **Koleksi dan playlist.** Tandai lagu favorit, sematkan playlist, dan edit metadata lagu yang sudah disimpan di **Collections**.
- **Pemutaran offline.** Unduh lagu satu per satu atau seluruh playlist sekaligus.
- **Antrean dan Up Next.** Susun antrean sendiri, gunakan radio YouTube, atau aktifkan rekomendasi berdasarkan analisis audio di perangkat. Mode **Offline** memilih rekomendasi secara lokal. Pemutaran lagu yang belum tersimpan tetap memerlukan internet.
- **Kontrol desktop.** Gunakan pemutar mini, tombol media di keyboard, dan ikon Resonance di area notifikasi Windows.
- **Metadata dengan AI.** Fitur opsional ini memakai OpenRouter atau OpenAI untuk mengambil judul dan nama artis dari judul dan deskripsi video. Anda bisa meninjau hasilnya di **Metadata Manager**. Permintaan dikirim ke layanan yang Anda pilih dan menggunakan kuota atau saldo akun Anda.

## Koleksi dan cadangan

Koleksi, favorit, playlist, dan edit metadata disimpan di perangkat. Ekspor katalog dari **Settings** mencakup data tersebut. File audio unduhan tersimpan terpisah di penyimpanan aplikasi.

**Settings → Storage & Sync** menyediakan sinkronisasi katalog opsional melalui Google Drive pada build yang mendukungnya. Unduhan perlu disimpan di masing-masing perangkat. Lihat [pemberitahuan privasi](PRIVACY.md) untuk mengetahui data yang dikirim ke Drive, YouTube, GitHub, dan penyedia metadata AI.

Menghapus lagu dari **Collections** juga menghapus unduhan, status favorit, dan lagu tersebut dari semua playlist. Untuk menghapus audio unduhan saja, gunakan **Delete download**.

Simpan backup katalog sebelum upgrade. Untuk memulihkannya, buka **Settings → Storage & Sync → Import catalogue**, pilih backup, dan periksa ringkasan di **Restore catalogue** sebelum menerapkannya.

## Bantuan dan masukan

Untuk melaporkan masalah, sertakan versi Resonance, versi Windows, dan langkah yang memunculkan masalah. Untuk gangguan pencarian, streaming, atau unduhan, Anda juga bisa menyertakan diagnostik dari **Settings → Export diagnostics** setelah meninjau isinya. [GitHub Issues](https://github.com/acvirya/resonance/issues)

Untuk build, pengujian, dan pengemasan installer, lihat [panduan pengembangan](docs/DEVELOPMENT.md). Pemberitahuan untuk komponen bawaan tersedia di [Third-party notices](tools/online/THIRD_PARTY.md).

## Lisensi

Kode Resonance tersedia di bawah [GNU GPL versi 3 atau yang lebih baru](LICENSE). Komponen pihak ketiga dan [bobot model opsional](tools/recommendation/README.md) memiliki ketentuan lisensi masing-masing.
