import tauri from './src-tauri/tauri.conf.json' with { type: 'json' };
import memory from './src-tauri/memory.json' with { type: 'json' };
import mediaProbe from './src-tauri/media-probe.json' with { type: 'json' };
import assets from './src-tauri/assets.json' with { type: 'json' };
import { svelte } from '@sveltejs/vite-plugin-svelte';
import { defineConfig } from 'vite';

export default defineConfig(({ mode }) => {
  const bench = mode === 'assets' || mode === 'memory' || mode === 'media-probe';
  const config =
    mode === 'assets'
      ? assets
      : mode === 'memory'
        ? memory
        : mode === 'media-probe'
          ? mediaProbe
          : tauri;
  return {
    plugins: [svelte()],
    clearScreen: false,
    server: {
      host: '127.0.0.1',
      port: 1420,
      strictPort: true,
      headers: {
        'Content-Security-Policy':
          'devCsp' in config.app.security ? config.app.security.devCsp : config.app.security.csp,
      },
      watch: { ignored: ['**/src-tauri/**'] },
    },
    build: {
      target: 'safari16.4',
      outDir: bench || mode === 'packaging' ? 'dist-' + mode : 'dist',
    },
  };
});
