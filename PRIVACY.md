# Privasi Resonance

## Data di perangkat

Resonance menyimpan katalog, favorit, playlist, edit metadata, sesi pemutaran, riwayat penggunaan, audio yang diunduh, dan cache di penyimpanan aplikasi. Riwayat pemutaran dan interaksi mentah dipertahankan selama 90 hari setelah verifikasi agregasi. Statistik harian dipertahankan selama 18 bulan dan total historis per trek disimpan untuk statistik dan rekomendasi. Error Log lokal menyimpan error hingga 30 hari. Statistik dan log ini tidak disinkronkan ke Google Drive.

## Pencarian dan pemutaran

Saat Anda mencari, membuka trek, memutar, menggunakan Radio, atau mengunduh audio, Resonance mengirim permintaan terkait ke YouTube atau YouTube Music. Layanan tersebut menerima data jaringan yang diperlukan untuk melayani permintaan, seperti alamat IP, serta kata kunci atau ID konten sesuai aktivitas. Pembaruan Windows memeriksa rilis melalui GitHub. [Kebijakan Privasi Google](https://policies.google.com/privacy) · [Pernyataan privasi GitHub](https://docs.github.com/en/site-policy/privacy-policies/github-general-privacy-statement)

## Sinkronisasi Google Drive

Jika dihubungkan, Resonance memakai ruang privat aplikasi di Google Drive untuk menyimpan perubahan Collections, favorit, playlist, dan edit metadata. Unduhan audio, cache, riwayat pemutaran, statistik, karakteristik audio, dan pengaturan tetap disimpan di perangkat. Anda bisa menjeda atau memutus sambungan lewat **Settings → Sync**. Memutus sambungan mempertahankan katalog lokal dan data yang sudah ada di Drive. Anda bisa mencabut akses melalui pengaturan akun Google. [Ruang data aplikasi Drive](https://developers.google.com/workspace/drive/api/guides/appdata) · [Koneksi pihak ketiga di akun Google](https://myaccount.google.com/connections)

## Ekstraksi metadata dengan AI

Saat ekstraksi dijalankan, Resonance mengirim judul dan deskripsi video ke penyedia yang Anda pilih, OpenAI atau OpenRouter. Pengaturan ekstraksi otomatis menentukan apakah permintaan dapat dimulai di latar belakang. Kuota, biaya, serta penanganan data permintaan mengikuti akun dan kebijakan penyedia. Anda dapat menonaktifkan ekstraksi otomatis atau melepas autentikasi penyedia melalui **Settings**. [Privasi OpenAI](https://openai.com/policies/privacy-policy/) · [Privasi OpenRouter](https://openrouter.ai/privacy)

## Ekspor dan bantuan

Anda dapat mengekspor katalog dan snapshot data dari **Settings**. File ekspor dan backup yang Anda simpan tetap berada di lokasi yang Anda pilih. **Export diagnostics** menghasilkan laporan lokal untuk Anda tinjau sebelum dibagikan. Bagikan hanya bagian yang diperlukan, terutama saat melaporkan masalah melalui forum publik. [GitHub Issues](https://github.com/acvirya/resonance/issues)
