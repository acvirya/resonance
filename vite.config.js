import { defineConfig } from 'vite';
import { sveltekit } from '@sveltejs/kit/vite';
import tailwindcss from '@tailwindcss/vite';
import process from 'node:process';
const host = process.env.TAURI_DEV_HOST;

// https://vite.dev/config/
export default defineConfig(() => ({
  plugins: [tailwindcss(), sveltekit()],
  // Verification workspaces share packages, but never Vite's mutable optimizer cache.
  cacheDir: process.env.RESONANCE_VERIFY ? '.vite-cache' : 'node_modules/.vite',
  // These imports are reached through Svelte routes and dynamic native adapters.
  // Discover them before serving the first page to avoid an optimizer-triggered reload.
  optimizeDeps: {
    include: [
      '@tauri-apps/api/core',
      '@tauri-apps/api/event',
      '@tauri-apps/api/path',
      '@tauri-apps/api/window',
      '@tauri-apps/plugin-dialog',
      '@tauri-apps/plugin-opener',
      'lucide-svelte',
    ],
  },

  // Vite options tailored for Tauri development and only applied in `tauri dev` or `tauri build`
  //
  // 1. prevent Vite from obscuring rust errors
  clearScreen: false,
  // 2. tauri expects a fixed port, fail if that port is not available
  server: {
    port: 1420,
    strictPort: true,
    host: host || '127.0.0.1',
    hmr: host
      ? {
          protocol: 'ws',
          host,
          port: 1421,
        }
      : undefined,
    watch: {
      // 3. tell Vite to ignore watching `src-tauri`
      ignored: [
        '**/src-tauri/**',
        '**/.svelte-kit/verification/**',
        '**/build/**',
        '**/test-results/**',
      ],
    },
  },
}));
