<script lang="ts">
  import PageHeader from '$lib/components/PageHeader.svelte';
  import MetadataSettings from '$lib/components/MetadataSettings.svelte';
  import { version as appVersion } from '../../../package.json';
  import { onMount } from 'svelte';
  import { isTauri } from '@tauri-apps/api/core';
  import { toasts } from '$lib/stores/toasts.svelte';
  import StorageUsage from '$lib/components/StorageUsage.svelte';
  import SelectField from '$lib/components/SelectField.svelte';
  import { preferences } from '$lib/stores/preferences.svelte';
  import type { SortField, SortOrder } from '$lib/services/catalogue-query';
  import { Volume2, Info, Trash2, LoaderCircle } from 'lucide-svelte';
  import { invoke } from '@tauri-apps/api/core';
  import { player } from '$lib/stores/player.svelte';
  import { open, save } from '@tauri-apps/plugin-dialog';
  import { undo } from '$lib/stores/undo.svelte';
  import { refreshCatalogue } from '$lib/services/catalogue';
  import { listen } from '@tauri-apps/api/event';
  import Drawer from '$lib/components/Drawer.svelte';
  import AppUpdates from '$lib/components/AppUpdates.svelte';
  type RestorePreview = {
    tracks: number;
    playlists: number;
    favorites: number;
    metadataEdits: number;
    added: number;
    updated: number;
    digest: string;
  };
  let restore = $state<{ path: string; preview: RestorePreview } | null>(null);
  let localBackups = $state<
    { name: string; path: string; created: number; bytes: number; kind: string }[]
  >([]);
  let selectedBackup = $state('');
  async function loadBackups() {
    try {
      localBackups = await invoke('catalogue_backups');
    } catch (error) {
      toasts.show(error);
    }
  }
  onMount(() => {
    if (isTauri()) void loadBackups();
  });
  async function previewRestore(path: string) {
    const preview = await invoke<RestorePreview>('catalogue_preview', { path });
    restore = { path, preview };
  }
  async function confirmRestore() {
    if (!restore || catalogueBusy) return;
    catalogueBusy = true;
    try {
      const summary = await invoke<{ tracks: number; playlists: number }>('catalogue_import', {
        path: restore.path,
        expectedDigest: restore.preview.digest,
      });
      restore = null;
      await undo.refresh();
      await refreshCatalogue();
      await loadBackups();
      toasts.show(
        `Katalog dipulihkan: ${summary.tracks} lagu, ${summary.playlists} playlist.`,
        'info',
      );
    } catch (error) {
      toasts.show(error);
    } finally {
      catalogueBusy = false;
    }
  }
  let auditId = $state<string | null>(null);
  let auditProgress = $state<{
    checked: number;
    total: number;
    bytes: number;
    phase: string;
  } | null>(null);
  let cancellingAudit = $state(false);
  let catalogueBusy = $state(false);
  let audit = $state<{
    checked: number;
    missing: number;
    corrupt: number;
    manifests: number;
    covers: number;
    recovered: number;
    incomplete: number;
    repaired: boolean;
    cancelled?: boolean;
    skipped?: number;
  } | null>(null);
  async function backup(action: 'export' | 'import') {
    if (catalogueBusy) return;
    catalogueBusy = true;
    try {
      const filters = [{ name: 'Resonance catalogue', extensions: ['json'] }];
      const path =
        action === 'export'
          ? await save({ defaultPath: 'resonance-catalogue.json', filters })
          : await open({ multiple: false, directory: false, filters });
      if (!path || Array.isArray(path)) return;
      if (action === 'import') {
        await previewRestore(path);
        return;
      }
      const summary = await invoke<{ tracks: number; playlists: number }>(`catalogue_${action}`, {
        path,
      });
      toasts.show(
        `Backup disimpan: ${summary.tracks} lagu, ${summary.playlists} playlist.`,
        'info',
      );
    } catch (error) {
      toasts.show(error);
    } finally {
      catalogueBusy = false;
    }
  }
  async function checkStorage(repair: boolean) {
    if (catalogueBusy) return;
    catalogueBusy = true;
    const jobId = crypto.randomUUID();
    auditId = jobId;
    auditProgress = { checked: 0, total: 0, bytes: 0, phase: 'scanning' };
    let unlisten: (() => void) | undefined;
    try {
      unlisten = await listen<{ jobId: string; progress: NonNullable<typeof auditProgress> }>(
        'catalogue-audit-progress',
        ({ payload }) => {
          if (payload.jobId === auditId) auditProgress = payload.progress;
        },
      );
      audit = await invoke('catalogue_audit', { repair, jobId });
      if (repair) {
        await undo.refresh();
        await refreshCatalogue();
      }
    } catch (error) {
      toasts.show(error);
    } finally {
      unlisten?.();
      auditId = null;
      cancellingAudit = false;
      catalogueBusy = false;
    }
  }
  async function cancelAudit() {
    if (!auditId || cancellingAudit) return;
    cancellingAudit = true;
    try {
      await invoke('cancel_catalogue_audit', { jobId: auditId });
    } catch (error) {
      cancellingAudit = false;
      toasts.show(error);
    }
  }
  type Version = { Ok: string; Err?: never } | { Err: string; Ok?: never };
  let tools = $state<{ ytDlp: Version; ffmpeg: Version; newpipe: Version } | null>(null);
  let checking = $state(false);
  let exportingDiagnostics = $state(false);
  async function exportDiagnostics() {
    exportingDiagnostics = true;
    try {
      const path = await save({
        defaultPath: 'resonance-diagnostics.json',
        filters: [{ name: 'Diagnostics', extensions: ['json'] }],
      });
      if (!path) return;
      await invoke('diagnostics_export', { path });
      toasts.show('Diagnostik disimpan.', 'info');
    } catch (error) {
      toasts.show(error);
    } finally {
      exportingDiagnostics = false;
    }
  }
  let error = $state('');
  onMount(() => {
    if (isTauri()) void preferences.refreshCacheStatus().catch((error) => toasts.show(error));
  });
  $effect(() => {
    if (error) toasts.show(error);
  });
  async function checkTools() {
    checking = true;
    error = '';
    try {
      tools = await invoke('online_status');
    } catch (e) {
      error = String(e);
    } finally {
      checking = false;
    }
  }
</script>

<div class="page-content">
  <PageHeader title="Settings" />

  <section class="panel space-y-4" aria-label="Window preferences">
    <h3 class="text-sm font-semibold">Jendela aplikasi</h3>
    <div class="max-w-sm space-y-2">
      <p class="text-xs text-zinc-400">Saat tombol Close atau Alt+F4 ditekan</p>
      <SelectField
        label="Close behavior"
        value={preferences.value.closeBehavior}
        options={[
          { value: 'tray', label: 'Hide to Tray' },
          { value: 'quit', label: 'Keluar dari aplikasi' },
        ]}
        onchange={(value) => preferences.update({ closeBehavior: value as 'tray' | 'quit' })}
      />
    </div>
    <p class="text-sm text-zinc-400">
      {preferences.value.closeBehavior === 'tray'
        ? 'Musik tetap diputar di tray. Buka kembali Resonance melalui ikon tray.'
        : 'Tutup aplikasi sepenuhnya dan hentikan pemutaran musik.'}
    </p>
  </section>
  <section class="panel space-y-4" aria-label="Collection preferences">
    <h3 class="text-sm font-semibold">Urutan pustaka</h3>
    <div class="grid gap-4 sm:grid-cols-2">
      <div class="min-w-0 space-y-2">
        <p class="text-xs text-zinc-400">Urutkan berdasarkan</p>
        <SelectField
          label="Sort tracks"
          value={preferences.value.sortField}
          options={[
            { value: 'title', label: 'Judul' },
            { value: 'artist', label: 'Artis' },
            { value: 'album', label: 'Album' },
            { value: 'duration', label: 'Durasi' },
          ]}
          onchange={(value) => preferences.update({ sortField: value as SortField })}
        />
      </div>
      <div class="min-w-0 space-y-2">
        <p class="text-xs text-zinc-400">Arah urutan</p>
        <SelectField
          label="Sort direction"
          value={preferences.value.sortOrder}
          options={[
            { value: 'asc', label: 'Menaik' },
            { value: 'desc', label: 'Menurun' },
          ]}
          onchange={(value) => preferences.update({ sortOrder: value as SortOrder })}
        />
      </div>
    </div>
  </section>
  <section class="panel space-y-4" aria-label="Bahasa judul lagu">
    <h3 class="text-sm font-semibold">Bahasa judul lagu</h3>
    <datalist id="track-title-languages">
      {#each ['original', 'English', 'Indonesian', 'Japanese', 'Chinese', 'Korean', 'Arabic', 'Latin', 'unknown'] as language (language)}
        <option value={language}>{language === 'original' ? 'Judul katalog' : language}</option>
      {/each}
    </datalist>
    <div class="grid gap-4 sm:grid-cols-2">
      {#each [{ label: 'Bahasa pilihan', key: 'titleLanguage' }, { label: 'Bahasa cadangan', key: 'titleFallbackLanguage' }] as const as { label, key } (key)}
        <label class="grid min-w-0 gap-2 text-xs text-zinc-400">
          <span>{label}</span>
          <input
            class="field text-sm"
            list="track-title-languages"
            maxlength="60"
            value={preferences.value[key]}
            onchange={(event) => {
              preferences.update({ [key]: event.currentTarget.value });
              event.currentTarget.value = preferences.value[key];
            }}
          />
        </label>
      {/each}
    </div>
    <p class="text-xs text-zinc-400">
      Gunakan nama bahasa seperti English atau Japanese. Pilih original untuk selalu menampilkan
      judul katalog.
    </p>
  </section>
  <MetadataSettings />

  <section class="panel space-y-4" aria-label="Managed music storage">
    <h3 class="text-sm font-semibold">Penyimpanan musik</h3>
    <p class="text-sm text-zinc-400">
      Download disimpan otomatis dalam penyimpanan khusus Resonance. Lagu yang sudah di-download
      tersedia offline dan tetap tersimpan saat cache dibersihkan.
    </p>
    <p class="text-xs text-zinc-500">
      Favorite, Add to playlist, dan Download otomatis menambahkan lagu ke Collections. Remove from
      collections menghapus download, cache, cover, status favorit, dan lagu dari semua playlist.
      Metadata lagu di Collections dapat diedit tanpa mengubah file audio.
    </p>
  </section>
  <section class="panel space-y-4" aria-label="Catalogue backup and recovery">
    <h3 class="text-sm font-semibold">Backup & pemulihan katalog</h3>
    <p class="text-sm leading-relaxed text-zinc-400">
      Simpan Collections, favorit, edit metadata, dan playlist beserta urutannya ke JSON tanpa
      audio. Impor menggabungkan katalog berdasarkan ID YouTube. Metadata dan playlist dengan ID
      yang sama mengikuti backup; koleksi lain dan download di perangkat tetap tersimpan.
    </p>
    <div class="flex flex-wrap gap-2">
      <button
        class="button-secondary"
        disabled={catalogueBusy}
        onclick={() => void backup('export')}>Export catalogue</button
      >
      <button
        class="button-secondary"
        disabled={catalogueBusy}
        onclick={() => void backup('import')}>Import catalogue</button
      >
    </div>
    <p class="text-xs leading-relaxed text-zinc-500">
      Backup otomatis dibuat setiap 24 jam saat aplikasi berjalan (7 salinan), sebelum restore (3
      salinan), sebelum update (3 salinan), dan database sebelum migrasi (3 salinan). Backup berada
      di perangkat ini; ekspor manual untuk menyimpan salinan di tempat lain.
    </p>
    {#if localBackups.length}
      <SelectField
        label="Backup otomatis"
        value={selectedBackup}
        onchange={(value) => (selectedBackup = value)}
        options={[
          { value: '', label: 'Pilih backup' },
          ...localBackups
            .filter((b) => b.name.endsWith('.json'))
            .map((b) => ({
              value: b.path,
              label: `${new Date(b.created * 1000).toLocaleString()} · ${b.kind}`,
            })),
        ]}
      />
      <button
        class="button-secondary"
        disabled={!selectedBackup || catalogueBusy}
        onclick={() => void previewRestore(selectedBackup).catch((error) => toasts.show(error))}
        >Preview restore</button
      >
    {/if}
    <p class="text-xs leading-relaxed text-zinc-500">
      Undo melalui menu Resonance: maksimal 50 perubahan dalam 24 jam. Riwayat katalog bertahan
      setelah restart; riwayat queue dan pengaturan berlaku selama sesi. Audio yang dihapus
      ditampung sementara sampai Undo kedaluwarsa. Play, Next, dan perubahan otomatis tidak dicatat.
    </p>
  </section>
  <section class="panel space-y-4" aria-label="Storage consistency">
    <h3 class="text-sm font-semibold">Periksa penyimpanan</h3>
    <p class="text-sm leading-relaxed text-zinc-400">
      Cocokkan database, manifest, ukuran file, dan SHA-256 audio. Repair memulihkan manifest/aset
      yang valid dan menandai audio hilang atau rusak sebagai belum tersedia offline. Collections,
      favorit, dan playlist tetap tersimpan; audio dapat di-download ulang melalui Downloads.
    </p>
    <div class="flex flex-wrap gap-2">
      <button
        class="button-secondary"
        disabled={catalogueBusy}
        onclick={() => void checkStorage(false)}>Check storage</button
      >
      <button
        class="button-secondary"
        disabled={catalogueBusy || !audit || (audit.repaired && !audit.cancelled)}
        onclick={() => void checkStorage(true)}>Repair storage</button
      >
      {#if auditId}<button
          class="button-secondary"
          disabled={cancellingAudit}
          onclick={() => void cancelAudit()}
          aria-label="Cancel storage audit">{cancellingAudit ? 'Membatalkan...' : 'Cancel'}</button
        >{/if}
    </div>
    {#if auditId && auditProgress}
      <div class="space-y-2" role="status" aria-label="Storage audit progress">
        <progress
          class="w-full accent-emerald-400"
          max={Math.max(1, auditProgress.total)}
          value={auditProgress.checked}
        ></progress>
        <p class="text-xs text-emerald-400">
          {auditProgress.checked} / {auditProgress.total} aset · {(
            auditProgress.bytes /
            1024 ** 2
          ).toFixed(1)} MB diperiksa
        </p>
      </div>
    {:else if catalogueBusy}<p role="status" class="text-xs text-emerald-400">
        Memproses katalog dan penyimpanan…
      </p>{/if}
    {#if audit}
      <div
        role="status"
        class="space-y-2 rounded-xl border border-zinc-800 p-3 text-sm text-zinc-400"
      >
        <p class="font-medium text-zinc-200">
          {audit.cancelled
            ? 'Pemeriksaan dibatalkan'
            : audit.repaired
              ? 'Perbaikan selesai'
              : 'Pemeriksaan selesai'} · {audit.checked} aset diperiksa
        </p>
        <p>
          {audit.missing} hilang · {audit.corrupt} rusak · {audit.manifests} manifest perlu diperbaiki
        </p>
        <p>
          {audit.covers} cover hilang · {audit.recovered} aset dapat dipulihkan · {audit.incomplete} file/folder
          belum lengkap
        </p>
        {#if audit.skipped}<p>
            {audit.skipped} aset berubah atau sedang digunakan; periksa ulang untuk memvalidasinya.
          </p>{/if}
        <p class="text-xs">
          Perbaikan disimpan per batch kecil dan dapat di-Undo per batch. Cancel mempertahankan
          batch yang sudah selesai. Transfer parsial tidak diteruskan berdasarkan byte. Job terputus
          dapat dimulai ulang di Downloads.
        </p>
      </div>
    {/if}
  </section>
  <section class="panel space-y-4" aria-label="Online audio cache">
    <h3 class="text-sm font-semibold">Cache audio online</h3>
    <label class="flex min-h-11 items-center justify-between gap-4 text-sm"
      ><span>Simpan audio untuk pemutaran berikutnya</span><input
        type="checkbox"
        class="h-5 w-5 shrink-0 accent-emerald-400"
        aria-label="Enable online audio cache"
        checked={preferences.value.cacheEnabled}
        onchange={(e) => preferences.update({ cacheEnabled: e.currentTarget.checked })}
      /></label
    >
    <p class="text-sm text-zinc-400">
      Cache menghemat waktu dan kuota dengan menyimpan audio di perangkat. Lagu yang paling lama
      tidak digunakan dihapus saat batas tercapai.
    </p>
    <label class="block max-w-xs space-y-2 text-xs text-zinc-400"
      >Jumlah maksimum lagu<input
        class="field"
        aria-label="Cached track limit"
        type="number"
        min="0"
        step="1"
        value={preferences.value.cacheLimit}
        onchange={(e) => {
          try {
            preferences.update({ cacheLimit: e.currentTarget.valueAsNumber });
          } catch (error) {
            toasts.show(error);
            e.currentTarget.value = String(preferences.value.cacheLimit);
          }
        }}
      /></label
    >
    <p class="text-xs text-zinc-500">
      Default 500 lagu. Gunakan 0 untuk tanpa batas. Lebih banyak lagu membutuhkan lebih banyak
      ruang penyimpanan.
    </p>
    <label class="block max-w-xs space-y-2 text-xs text-zinc-400"
      >Ukuran maksimum cache (GB)
      <input
        class="field"
        aria-label="Cache size limit in GB"
        type="number"
        min="0"
        max="1024"
        step="0.1"
        value={preferences.value.cacheGB}
        onchange={(e) => {
          try {
            preferences.update({ cacheGB: e.currentTarget.valueAsNumber });
          } catch (error) {
            toasts.show(error);
            e.currentTarget.value = String(preferences.value.cacheGB);
          }
        }}
      />
    </label>
    <p class="text-xs text-zinc-500">
      Default 5 GB (1 GB = 1024³ byte). Kedua batas cache berlaku bersamaan; 0 menonaktifkan batas
      terkait. Download tidak ikut dibersihkan.
    </p>
    {#if preferences.cacheStatus}<p class="text-xs text-zinc-400" role="status">
        {preferences.cacheStatus.tracks} lagu tersimpan &middot; {(
          preferences.cacheStatus.bytes /
          1024 /
          1024
        ).toFixed(1)} MB
      </p>{/if}
    <StorageUsage />
    <button
      class="button-secondary inline-flex items-center gap-2"
      aria-label="Clear audio cache"
      aria-busy={preferences.clearingCache}
      disabled={preferences.clearingCache}
      onclick={() => void preferences.clearCache().catch((error) => toasts.show(error))}
    >
      {#if preferences.clearingCache}<LoaderCircle class="h-4 w-4 animate-spin" />{:else}<Trash2
          class="h-4 w-4"
        />{/if}
      {preferences.clearingCache ? 'Membersihkan...' : 'Clear cache'}
    </button>
  </section>
  <section class="panel space-y-4">
    <h3 class="text-sm font-semibold text-white">YouTube tools</h3>
    <p class="text-sm text-zinc-400">
      Pencarian, pemutaran, dan download siap digunakan. Jika sumber utama gagal, aplikasi otomatis
      mencoba sumber cadangan. Metadata lagu diambil dari YouTube Music.
    </p>
    <p class="text-xs text-zinc-500">
      Komponen online disertakan bersama aplikasi dan diperbarui melalui versi aplikasi terbaru.
    </p>
    <button onclick={() => void checkTools()} disabled={checking} class="button-secondary"
      >{checking ? 'Checking...' : 'Check online tools'}</button
    >
    <button
      class="button-secondary"
      disabled={exportingDiagnostics}
      onclick={() => void exportDiagnostics()}
      >{exportingDiagnostics ? 'Menyiapkan diagnostik…' : 'Export diagnostics'}</button
    >
    <p class="text-xs text-zinc-500">
      Diagnostik berisi versi komponen, durasi operasi dan kategori kegagalan provider (maksimal 256
      operasi sesi ini). Judul lagu, pencarian dan URL stream tidak dicatat.
    </p>
    {#if tools}
      {#each [['yt-dlp', tools.ytDlp], ['NewPipe', tools.newpipe], ['FFmpeg', tools.ffmpeg]] as [name, status]}
        <p
          class="rounded-xl border border-zinc-800 bg-zinc-950/60 p-3 text-xs leading-relaxed break-words"
          class:text-rose-400={typeof status !== 'string' && !!status.Err}
        >
          <strong>{name}</strong>: {typeof status === 'string' ? status : (status.Ok ?? status.Err)}
        </p>
      {/each}
    {/if}
  </section>

  <!-- Section 2: Audio & App Info -->
  <section class="panel space-y-4" aria-label="Audio preferences">
    <div class="flex items-center gap-3">
      <Volume2 class="h-5 w-5 text-emerald-400" />
      <div>
        <h3 class="text-sm font-semibold text-white">Audio Engine</h3>
        <p class="text-xs text-zinc-400">Output audio untuk streaming dan download offline</p>
      </div>
    </div>
    <div class="max-w-sm space-y-2">
      <div class="flex items-center justify-between gap-4 text-sm">
        <label for="settings-volume">Volume pemutaran</label>
        <output for="settings-volume" class="font-mono text-xs text-zinc-400"
          >{player.volume}%</output
        >
      </div>
      <input
        id="settings-volume"
        aria-label="Playback volume"
        type="range"
        min="0"
        max="100"
        step="1"
        value={player.volume}
        oninput={(event) => player.setVolume(Number(event.currentTarget.value))}
        class="settings-volume w-full"
        style={`--volume: ${player.volume}%;`}
      />
    </div>
    <div class="grid grid-cols-2 gap-4 text-xs">
      <div class="rounded-xl border border-zinc-800/80 bg-zinc-950/60 p-3">
        <span class="text-zinc-500">Output Sink</span>
        <p class="mt-1 font-medium text-zinc-200">Default OS Audio Device</p>
      </div>
      <div class="rounded-xl border border-zinc-800/80 bg-zinc-950/60 p-3">
        <span class="text-zinc-500">Volume Level</span>
        <p class="mt-1 font-medium text-zinc-200">{player.volume}%</p>
      </div>
    </div>
  </section>

  <AppUpdates />
  <!-- Section 3: About -->
  <section class="panel space-y-3">
    <div class="flex items-center gap-3">
      <Info class="h-5 w-5 text-emerald-400" />
      <h3 class="text-sm font-semibold text-white">About Resonance</h3>
    </div>
    <p class="text-xs text-zinc-400">
      Resonance Music Player v{appVersion} • Built with Tauri v2, Rust, Svelte 5 & Tailwind CSS.
    </p>
  </section>
</div>

{#if restore}
  <Drawer
    label="Restore catalogue"
    heading="Pratinjau pemulihan"
    busy={catalogueBusy}
    onclose={() => (restore = null)}
  >
    <div class="min-h-0 space-y-5 overflow-y-auto px-5 pt-2 pb-5">
      <p class="text-sm text-zinc-400">
        Audio tidak disertakan. Isi backup digabungkan dengan katalog saat ini. Metadata, favorit,
        dan playlist dengan ID yang sama akan mengikuti backup. Perubahan ini dapat di-Undo.
      </p>
      <dl class="grid grid-cols-2 gap-4 text-sm">
        {#each [['Collections', restore.preview.tracks], ['Playlist', restore.preview.playlists], ['Favorit', restore.preview.favorites], ['Edit metadata', restore.preview.metadataEdits], ['Lagu baru', restore.preview.added], ['Lagu diperbarui', restore.preview.updated]] as [label, count]}
          <div class="rounded-xl border border-zinc-800 p-3">
            <dt class="text-zinc-400">{label}</dt>
            <dd class="mt-1 text-lg font-semibold">{count}</dd>
          </div>
        {/each}
      </dl>
      <p class="text-xs text-zinc-400">Backup katalog saat ini dibuat sebelum pemulihan.</p>
      <div class="flex flex-wrap gap-3">
        <button
          class="button-secondary"
          data-drawer-focus
          disabled={catalogueBusy}
          onclick={() => (restore = null)}>Cancel</button
        >
        <button
          class="button-primary"
          disabled={catalogueBusy}
          onclick={() => void confirmRestore()}
          >{catalogueBusy ? 'Memulihkan…' : 'Confirm restore'}</button
        >
      </div>
    </div>
  </Drawer>
{/if}

<style>
  .settings-volume {
    appearance: none;
    height: 44px;
    border: 0;
    border-radius: 99px;
    cursor: pointer;
    background: linear-gradient(to right, #34d399 var(--volume), #3f3f46 var(--volume)) center /
      100% 4px no-repeat;
  }
  .settings-volume::-webkit-slider-runnable-track {
    height: 4px;
    background: transparent;
  }
  .settings-volume::-webkit-slider-thumb {
    appearance: none;
    width: 14px;
    height: 14px;
    margin-top: -5px;
    border-radius: 50%;
    background: #fafafa;
  }
  .settings-volume::-moz-range-track {
    height: 4px;
    background: transparent;
  }
  .settings-volume::-moz-range-thumb {
    width: 14px;
    height: 14px;
    border: 0;
    border-radius: 50%;
    background: #fafafa;
  }
</style>
