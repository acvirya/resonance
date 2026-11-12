import type { Track } from '$lib/types/music';
import { isTrack } from '$lib/stores/playlists.svelte';
let database: Promise<IDBDatabase> | undefined;
function open(): Promise<IDBDatabase> {
  return (database ??= new Promise((resolve, reject) => {
    const request = indexedDB.open('resonance-library', 1);
    request.onupgradeneeded = () => request.result.createObjectStore('folders');
    request.onsuccess = () => {
      request.result.onversionchange = () => {
        request.result.close();
        database = undefined;
      };
      resolve(request.result);
    };
    request.onerror = () => {
      database = undefined;
      reject(request.error);
    };
  }));
}
// Structured cloning and IndexedDB disk I/O avoid serializing thousands of tracks
// into synchronous localStorage on the UI thread.
export async function saveFolderSnapshot(folder: string, tracks: Track[] | null): Promise<void> {
  if (typeof indexedDB === 'undefined') return;
  const db = await open();
  await new Promise<void>((resolve, reject) => {
    const transaction = db.transaction('folders', 'readwrite');
    const store = transaction.objectStore('folders');
    if (tracks === null) store.delete(folder);
    else store.put(tracks, folder);
    transaction.oncomplete = () => resolve();
    transaction.onabort = transaction.onerror = () => reject(transaction.error);
  });
}
export async function readFolderSnapshots(folders: string[]): Promise<Map<string, Track[]>> {
  const result = new Map<string, Track[]>();
  if (typeof indexedDB === 'undefined' || !folders.length) return result;
  const db = await open();
  await new Promise<void>((resolve, reject) => {
    const transaction = db.transaction('folders', 'readonly');
    for (const folder of folders) {
      const request = transaction.objectStore('folders').get(folder);
      request.onsuccess = () => {
        if (Array.isArray(request.result) && request.result.every(isTrack))
          result.set(folder, request.result);
      };
    }
    transaction.oncomplete = () => resolve();
    transaction.onabort = transaction.onerror = () => reject(transaction.error);
  });
  return result;
}
