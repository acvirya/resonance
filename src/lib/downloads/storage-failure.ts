export function storageFailure(
  error: unknown,
): { message: string; requiredBytes: number } | undefined {
  const message = error instanceof Error ? error.message : String(error);
  if (
    (typeof error === 'object' &&
      error !== null &&
      'name' in error &&
      error.name === 'QuotaExceededError') ||
    /disk space is low|disk (?:is )?full|not enough space on (?:the )?disk|no space left on device|quota exceeded|disk quota|\bENOSPC\b|\bSQLITE_FULL\b|\bos error (28|39|112)\b|\bIO error\b.*\bbacking store\b/i.test(
      message,
    )
  ) {
    const requiredBytes = Number(/Required free space: (\d+) bytes\./i.exec(message)?.[1]);
    return {
      message: message || 'Storage quota exceeded.',
      requiredBytes: Number.isSafeInteger(requiredBytes) ? requiredBytes : 0,
    };
  }
}
