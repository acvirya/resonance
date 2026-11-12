/** Versioned, recoverable UI preferences. Never persist signed stream URLs. */
export function readSaved<T>(key: string, fallback: T, valid: (value: unknown) => value is T): T {
  try {
    const value: unknown = JSON.parse(localStorage.getItem(`resonance.v1.${key}`) ?? 'null');
    return valid(value) ? value : fallback;
  } catch {
    return fallback;
  }
}

export function save(key: string, value: unknown): void {
  localStorage.setItem(`resonance.v1.${key}`, JSON.stringify(value));
}

export const isStringList = (value: unknown): value is string[] =>
  Array.isArray(value) && value.every((item) => typeof item === 'string');

export function fuzzyMatch(query: string, text: string): boolean {
  const normalize = (value: string) =>
    value
      .normalize('NFD')
      .replace(/\p{Diacritic}/gu, '')
      .toLowerCase();
  const haystack = normalize(text);
  return normalize(query)
    .trim()
    .split(/\s+/)
    .every((word) => {
      let index = 0;
      for (const char of haystack) if (char === word[index]) index++;
      return index === word.length;
    });
}
