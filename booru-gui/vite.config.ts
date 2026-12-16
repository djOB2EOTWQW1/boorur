import tauri from './src-tauri/tauri.conf.json' with { type: 'json' };
import { svelte } from '@sveltejs/vite-plugin-svelte';
import { defineConfig } from 'vite';

export default defineConfig({
  plugins: [svelte()],
  clearScreen: false,
  server: {
    host: '127.0.0.1',
    port: 1420,
    strictPort: true,
    headers: { 'Content-Security-Policy': tauri.app.security.devCsp },
    watch: { ignored: ['**/src-tauri/**'] },
  },
  build: { target: 'safari16.4' },
});
