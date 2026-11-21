// Saved jobs from earlier releases contain human-readable messages.
const legacyMessages = new Map([
  [
    'Ruang disk hampir penuh. Kosongkan penyimpanan sebelum melanjutkan download (cadangan minimum 256 MB).',
    'Disk space is low. Free up space to continue downloading. The app reserves at least 256 MB.',
  ],
  [
    'OpenRouter gagal mengekstrak lagu dalam Batch. Lihat detail Batch di OpenRouter atau coba kembali.',
    'OpenRouter could not extract metadata for this track. Check the batch details in OpenRouter or retry.',
  ],
  [
    'Pengiriman Batch belum bisa dipastikan. Periksa Batch di OpenRouter sebelum mencoba kembali.',
    'Batch submission could not be verified. Check the batch in OpenRouter before retrying.',
  ],
  [
    'Reasoning pilihan tidak tersedia untuk model dan provider ini. Periksa Metadata Manager.',
    'This model and provider do not support the selected reasoning setting. Check Metadata Manager.',
  ],
  [
    'OpenRouter menolak Batch. Lihat detail Batch di OpenRouter atau pilih provider lain.',
    'OpenRouter rejected the batch. Check the batch details in OpenRouter or choose another provider.',
  ],
  [
    'Model tidak tersedia untuk ekstraksi teks. Pilih model lain di Metadata Manager.',
    'This model is unavailable for text extraction. Choose another model in Metadata Manager.',
  ],
  [
    'OpenRouter tidak mengembalikan ID Batch. Periksa Batch sebelum mencoba kembali.',
    'OpenRouter did not return a batch ID. Check the batch in OpenRouter before retrying.',
  ],
  [
    'Pengiriman Batch terputus. Periksa Batch di OpenRouter sebelum mencoba kembali.',
    'Batch submission was interrupted. Check the batch in OpenRouter before retrying.',
  ],
  [
    'Provider pilihan tidak lagi tersedia. Pilih provider lain di Metadata Manager.',
    'The selected provider is no longer available. Choose another provider in Metadata Manager.',
  ],
  [
    'Respons model terpotong. Coba reasoning yang lebih rendah atau model lain.',
    'The model response was cut off. Try a lower reasoning setting or another model.',
  ],
  [
    'Model atau endpoint OpenRouter tidak tersedia. Periksa pengaturan model.',
    'The OpenRouter model or endpoint is unavailable. Check the model settings.',
  ],
  [
    'Hasil Batch tidak tersedia untuk API key ini atau sudah kedaluwarsa.',
    'Batch results are unavailable for this API key or have expired.',
  ],
  [
    'Audio tersimpan rusak. Jalankan Repair storage lalu download ulang.',
    'The saved audio is corrupt. Run Repair storage, then download it again.',
  ],
  [
    'Aset lama masih digunakan. Coba lagi setelah pemutaran berhenti.',
    'The existing audio file is in use. Try again after playback stops.',
  ],
  [
    'Lagu harus ada di Collections dan belum memiliki ekstraksi aktif',
    'Add the track to Collections and wait for any active extraction to finish before trying again',
  ],
  [
    'Model tidak menemukan metadata dari judul atau deskripsi video',
    'The model found no metadata in the video title or description',
  ],
  [
    'Unduhan dibatalkan: tindakan telah di-Undo atau kedaluwarsa',
    'Download cancelled because the action was undone or expired',
  ],
  [
    'OpenRouter menghentikan respons sebelum metadata selesai.',
    'OpenRouter ended the response before the metadata was complete.',
  ],
  [
    'Respons metadata model bukan JSON dengan skema yang valid',
    'The model did not return valid metadata in the expected JSON format',
  ],
  [
    'Audio offline tidak tersedia. Retry untuk download ulang.',
    'Offline audio is unavailable. Choose Retry to download it again.',
  ],
  [
    'Katalog OpenRouter tidak dapat dibaca. Coba muat ulang.',
    'Could not read the OpenRouter catalogue. Try reloading.',
  ],
  [
    'Batch OpenRouter kedaluwarsa. Coba ekstrak kembali.',
    'The OpenRouter batch expired. Try extracting again.',
  ],
  [
    'Versi katalog dibuat oleh Resonance yang lebih baru',
    'This catalogue was created by a newer version of Resonance',
  ],
  [
    'Pilih provider Batch yang mendukung reasoning ini.',
    'Choose a batch provider that supports this reasoning setting.',
  ],
  [
    'Video ini dibatasi wilayah, usia, atau akses akun.',
    'This video has region, age, or account restrictions.',
  ],
  [
    'Video ini telah dihapus atau tidak lagi tersedia.',
    'This video was removed or is no longer available.',
  ],
  [
    'Batas per menit model gratis OpenRouter tercapai',
    'The free OpenRouter model reached its per-minute rate limit',
  ],
  [
    'OpenRouter menolak ukuran atau format permintaan',
    'OpenRouter rejected the request size or format',
  ],
  [
    'Permintaan OpenRouter tidak dapat dikirim ulang',
    'The OpenRouter request cannot be sent again',
  ],
  [
    'Provider OpenRouter sedang membatasi permintaan',
    'The selected OpenRouter provider is rate limiting requests',
  ],
  [
    'Batas kredit atau anggaran OpenRouter tercapai',
    'The OpenRouter credit or budget limit was reached',
  ],
  [
    'OpenRouter memblokir permintaan untuk lagu ini',
    'OpenRouter blocked the request for this track',
  ],
  [
    'Respons OpenRouter terputus atau tidak valid',
    'The OpenRouter response was interrupted or invalid',
  ],
  [
    'OpenRouter menunggu permintaan aktif selesai',
    'OpenRouter is waiting for active requests to finish',
  ],
  ['Periksa konfigurasi permintaan OpenRouter', 'Check the OpenRouter request settings'],
  ['Perangkat ekstraksi audio belum tersedia.', 'The audio extraction tools are unavailable.'],
  ['OpenRouter menolak konten untuk lagu ini', 'OpenRouter rejected the content for this track'],
  ['Permintaan ke OpenRouter kehabisan waktu', 'The OpenRouter request timed out'],
  ['OpenRouter tidak mengembalikan metadata', 'OpenRouter returned no metadata'],
  ['NewPipe tidak dibundel pada adapter ini', 'NewPipe is not bundled with this adapter'],
  ['Unduhan dibatalkan: track telah dihapus', 'Download cancelled because the track was removed'],
  ['OpenRouter gagal menyelesaikan respons', 'OpenRouter could not complete the response'],
  ['Status Batch OpenRouter tidak dikenali', 'Unknown OpenRouter batch status'],
  ['Batas permintaan OpenRouter tercapai', 'The OpenRouter rate limit was reached'],
  ['Respons OpenRouter terlalu besar', 'The OpenRouter response is too large'],
  ['Respons metadata terlalu besar', 'The metadata response is too large'],
  ['Pekerjaan metadata sudah berubah', 'The metadata job has changed'],
  ['Konfigurasi Batch hilang', 'The batch configuration is missing'],
  ['Provider membatalkan Batch OpenRouter.', 'The provider cancelled the OpenRouter batch.'],
  ['Metadata Music tidak lengkap', 'YouTube Music metadata is incomplete'],
  ['Identitas video tidak cocok', 'The video ID does not match'],
  ['Trek sudah tidak tersedia', 'The track is no longer available'],
  ['Cover melebihi 5 MB', 'Cover art exceeds 5 MB'],
  ['Proses melewati batas waktu 90 detik', 'The process timed out after 90 seconds'],
  ['Tidak ada stream audio yang tersedia', 'No audio stream is available'],
  ['Periksa API key dan izin OpenRouter', 'Check the OpenRouter API key and permissions'],
  ['Koneksi ke sumber audio bermasalah.', 'Could not connect to the audio source.'],
  ['Koneksi ke OpenRouter bermasalah', 'Could not connect to OpenRouter'],
  ['Batas kredit OpenRouter tercapai', 'The OpenRouter credit limit was reached'],
  ['Koneksi download tidak merespons', 'The download connection is not responding'],
  ['Permintaan download tidak valid', 'Invalid download request'],
  ['Layanan audio belum tersedia.', 'The audio source is unavailable.'],
  ['Permintaan Batch tidak valid', 'Invalid batch request'],
  ['Audio tidak tersedia offline', 'Audio is unavailable offline'],
  ['Unduhan melewati batas waktu', 'The download timed out'],
  ['Format audio tidak didukung', 'Unsupported audio format'],
  ['Video ini bersifat private.', 'This video is private.'],
  ['Sumber audio gagal diputar.', 'Could not play the audio source.'],
  ['ID YouTube tidak tersedia', 'Missing YouTube ID'],
  ['batas percobaan tercapai', 'retry limit reached'],
  ['Model Batch tidak valid', 'Invalid batch model'],
  ['ID job sedang digunakan', 'This download job ID is already in use'],
  ['Track tidak ditemukan', 'Track not found'],
  ['ID Batch tidak valid', 'Invalid batch ID'],
  ['Audio tidak lengkap', 'The audio download is incomplete'],
  ['Unduhan dibatalkan', 'Download cancelled'],
  ['Perangkat offline.', 'Your device is offline.'],
]);

const legacyPrefixes = [
  ['Deskripsi YouTube tidak dapat diambil:', 'Could not retrieve the YouTube description:'],
  ['Metadata tidak valid:', 'Invalid metadata:'],
  ['Layanan audio belum tersedia.', 'The audio source is unavailable.'],
  ['Tidak dapat menjalankan komponen aplikasi ', 'Could not start the bundled tool '],
] as const;

export function jobErrorMessage(error: string): string {
  const retryLimit = ' · batas percobaan tercapai';
  const hasRetryLimit = error.endsWith(retryLimit);
  let message = hasRetryLimit ? error.slice(0, -retryLimit.length) : error;

  const fullTranslation = legacyMessages.get(message);
  if (fullTranslation) message = fullTranslation;
  else {
    for (const [old, translated] of legacyPrefixes) {
      message = message.replaceAll(old, translated);
    }
    message = message.replace(
      /OpenRouter menolak permintaan \(HTTP (\d{3})\)/g,
      'OpenRouter rejected the request (HTTP $1)',
    );
  }

  return hasRetryLimit ? `${message} · retry limit reached` : message;
}
