import { copyFile, mkdir, readFile, writeFile } from 'node:fs/promises';
import { resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { marked } from 'marked';

const source = (path) => new URL(path, import.meta.url);
const output = resolve(process.argv[2] ?? fileURLToPath(source('dist')));

function page(title, base, content) {
  return `<!doctype html>
<html lang="en">
<head>
  <meta charset="utf-8">
  <meta name="viewport" content="width=device-width, initial-scale=1">
  <title>${title}</title>
  <link rel="icon" href="${base}resonance.png" type="image/png">
  <link rel="stylesheet" href="${base}style.css">
</head>
<body>
  <main>
${content}
  </main>
  <footer>
    <a href="${base}">Resonance</a>
    <a href="${base}privacy/">Privacy Policy</a>
    <a href="https://github.com/acvirya/resonance/issues">Support</a>
  </footer>
</body>
</html>
`;
}

const [home, policy] = await Promise.all([
  readFile(source('home.html'), 'utf8'),
  readFile(source('../PRIVACY.md'), 'utf8'),
]);

await Promise.all([
  mkdir(resolve(output, 'privacy'), { recursive: true }),
  mkdir(resolve(output, 'beta'), { recursive: true }),
]);
await Promise.all([
  writeFile(resolve(output, 'index.html'), page('Resonance', './', home)),
  writeFile(resolve(output, 'privacy/index.html'), page('Resonance Privacy Policy', '../', marked.parse(policy))),
  copyFile(source('style.css'), resolve(output, 'style.css')),
  copyFile(source('../static/favicon.png'), resolve(output, 'resonance.png')),
  copyFile(source('beta/android.json'), resolve(output, 'beta/android.json')),
  copyFile(source('beta/latest.json'), resolve(output, 'beta/latest.json')),
]);
