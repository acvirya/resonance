import { isTauri } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';

export const ERROR_LOG_RETENTION_MS = 30 * 24 * 60 * 60 * 1000;
export const ERROR_LOG_PAGE_SIZE = 30;
const databaseName = 'resonance-error-log';
const errors = 'errors';

export type ErrorLogCursor = { at: number; id: string };
export type ErrorLogEntry = ErrorLogCursor & {
  area: string;
  message: string;
  context: string;
};

let database: Promise<IDBDatabase> | undefined;

function openLog(): Promise<IDBDatabase> {
  return (database ??= new Promise<IDBDatabase>((resolve, reject) => {
    const request = indexedDB.open(databaseName, 1);
    request.onupgradeneeded = () =>
      request.result.createObjectStore(errors, { keyPath: ['at', 'id'] });
    request.onsuccess = () => {
      const db = request.result;
      db.onversionchange = () => {
        db.close();
        database = undefined;
      };
      db.onclose = () => (database = undefined);
      resolve(db);
    };
    request.onerror = () => reject(request.error);
  }).catch((error) => {
    database = undefined;
    throw error;
  }));
}

function committed(transaction: IDBTransaction): Promise<void> {
  return new Promise((resolve, reject) => {
    transaction.oncomplete = () => resolve();
    transaction.onabort = () =>
      reject(transaction.error ?? new Error('Error log transaction aborted'));
  });
}

export function redactErrorText(text: string): string {
  return text
    .replace(/https?:\/\/[^\s<>"'`\\]+/gi, (address) => {
      try {
        const url = new URL(address);
        if (/\/stream\//.test(url.pathname)) return `${url.origin}/stream/[redacted]`;
        return `${url.origin}${url.pathname}`;
      } catch {
        return '[redacted URL]';
      }
    })
    .replace(/\b(?:authorization|cookie|set-cookie)["']?\s*:\s*[^\r\n]+/gi, '[redacted header]')
    .replace(/\bBearer\s+[\w.+/-]+=*/gi, 'Bearer [redacted]')
    .replace(/\b(sk-[a-z0-9_-]{6,})\b/gi, '[redacted key]')
    .replace(
      /\b(api[_ -]?key|access[_ -]?token|refresh[_ -]?token|client[_ -]?secret)(["']?\s*[:=]\s*["']?)[^\s,;"'}]+/gi,
      '$1$2[redacted]',
    )
    .trim()
    .slice(0, 3000);
}

export function recordError(area: string, cause: unknown, context = ''): void {
  if (typeof indexedDB === 'undefined') return;
  const detail = cause instanceof Error ? `${cause.name}: ${cause.message}` : String(cause ?? '');
  const message = redactErrorText(detail);
  if (!message) return;
  const entry: ErrorLogEntry = {
    id: crypto.randomUUID(),
    at: Date.now(),
    area: redactErrorText(area).slice(0, 100),
    message,
    context: redactErrorText(context).slice(0, 500),
  };
  void openLog()
    .then(async (db) => {
      const transaction = db.transaction(errors, 'readwrite');
      const done = committed(transaction);
      transaction.objectStore(errors).put(entry);
      await done;
    })
    .catch(() => {
      // Disk or browser storage failure must never interfere with the original action.
    });
}

export async function pruneErrorLog(now = Date.now()): Promise<void> {
  const db = await openLog();
  const transaction = db.transaction(errors, 'readwrite');
  const done = committed(transaction);
  transaction
    .objectStore(errors)
    .delete(IDBKeyRange.upperBound([now - ERROR_LOG_RETENTION_MS], true));
  await done;
}

export async function readErrorLog(
  before?: ErrorLogCursor,
  now = Date.now(),
): Promise<ErrorLogEntry[]> {
  const cutoff = now - ERROR_LOG_RETENTION_MS;
  if (before && before.at < cutoff) return [];
  const db = await openLog();
  return new Promise((resolve, reject) => {
    const request = db
      .transaction(errors)
      .objectStore(errors)
      .openCursor(
        IDBKeyRange.bound([cutoff], before ? [before.at, before.id] : [now + 1], false, true),
        'prev',
      );
    const entries: ErrorLogEntry[] = [];
    request.onsuccess = () => {
      const cursor = request.result;
      if (!cursor || entries.length === ERROR_LOG_PAGE_SIZE) {
        resolve(entries);
        return;
      }
      entries.push(cursor.value);
      cursor.continue();
    };
    request.onerror = () => reject(request.error);
  });
}

export function connectErrorLog(): () => void {
  const captureError = (event: ErrorEvent) =>
    recordError('Runtime', event.error ?? event.message, window.location.pathname);
  const captureRejection = (event: PromiseRejectionEvent) =>
    recordError('Unhandled operation', event.reason, window.location.pathname);
  const prune = () => void pruneErrorLog().catch(() => {});
  window.addEventListener('error', captureError);
  window.addEventListener('unhandledrejection', captureRejection);
  const native = isTauri()
    ? listen<{ area: string; message: string; context?: string | null }>(
        'diagnostic-error',
        ({ payload }) => recordError(payload.area, payload.message, payload.context ?? ''),
      )
    : undefined;
  void native?.catch((cause) => recordError('Error Log', cause, 'Subscribe to native errors'));
  prune();
  const timer = setInterval(prune, 60 * 60 * 1000);
  return () => {
    clearInterval(timer);
    window.removeEventListener('error', captureError);
    window.removeEventListener('unhandledrejection', captureRejection);
    void native?.then((unlisten) => unlisten()).catch(() => {});
  };
}
