import type { Track } from '$lib/types/music';
import { isTrack } from './tracks';
function open(): Promise<IDBDatabase> {
  return new Promise((resolve, reject) => {
    const request = indexedDB.open('resonance-library', 1);
    request.onupgradeneeded = () => request.result.createObjectStore('folders');
    request.onsuccess = () => resolve(request.result);
    request.onerror = () => reject(request.error);
  });
}
export async function readFolderSnapshots(folders: string[]): Promise<Map<string, Track[]>> {
  const result = new Map<string, Track[]>();
  if (!folders.length) return result;
  const db = await open();
  try {
    await new Promise<void>((resolve, reject) => {
      const transaction = db.transaction('folders', 'readonly');
      for (const folder of folders) {
        const request = transaction.objectStore('folders').get(folder);
        request.onsuccess = () => {
          if (request.result === undefined) return;
          if (Array.isArray(request.result) && request.result.every(isTrack)) {
            result.set(folder, request.result);
          } else {
            reject(new Error(`Invalid legacy folder snapshot: ${folder}`));
          }
        };
      }
      transaction.oncomplete = () => resolve();
      transaction.onabort = transaction.onerror = () => reject(transaction.error);
    });
  } finally {
    db.close();
  }
  return result;
}
