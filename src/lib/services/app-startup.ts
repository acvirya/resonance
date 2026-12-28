import { isTauri } from '@tauri-apps/api/core';
import { downloads } from '$lib/downloads/downloads.svelte';
import { library } from '$lib/stores/library.svelte';
import { playlists } from '$lib/stores/playlists.svelte';
import { toasts } from '$lib/stores/toasts.svelte';
import { undo } from '$lib/stores/undo.svelte';
import { initializeLibrary } from './library';

/** Native catalogue migration precedes reconciliation of persisted download jobs. */
export async function restoreApplicationData(): Promise<boolean> {
  let migrated = true;
  if (isTauri()) {
    migrated = await initializeLibrary((message) => toasts.show(message));
  } else {
    playlists.restore();
    library.ready = true;
  }
  await Promise.all([
    undo.refresh(),
    downloads
      .initialize()
      .catch((error) => toasts.show(`Could not restore the download queue: ${String(error)}`)),
  ]);
  return migrated;
}
