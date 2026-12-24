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
