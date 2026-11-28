/** A missing key is normal. A migration must distinguish it from unreadable data. */
export function readStored<T>(key: string, fallback: T, valid: (value: unknown) => value is T): T {
  const raw = localStorage.getItem(`resonance.v1.${key}`);
  if (raw === null) return fallback;
  const value: unknown = JSON.parse(raw);
  if (!valid(value)) throw new Error(`Invalid stored data for ${key}`);
  return value;
}

export function readSaved<T>(key: string, fallback: T, valid: (value: unknown) => value is T): T {
  try {
    return readStored(key, fallback, valid);
  } catch {
    return fallback;
  }
}

export function save(key: string, value: unknown): void {
  localStorage.setItem(`resonance.v1.${key}`, JSON.stringify(value));
}

export const isStringList = (value: unknown): value is string[] =>
  Array.isArray(value) && value.every((item) => typeof item === 'string');
