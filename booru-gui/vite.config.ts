import tauri from './src-tauri/tauri.conf.json' with { type: 'json' };
import windows from './src-tauri/tauri.windows.conf.json' with { type: 'json' };
import memory from './src-tauri/memory.json' with { type: 'json' };
import mediaProbe from './src-tauri/media-probe.json' with { type: 'json' };
import assets from './src-tauri/assets.json' with { type: 'json' };
import { svelte } from '@sveltejs/vite-plugin-svelte';
import { defineConfig } from 'vite';

export default defineConfig(({ mode }) => {
  const target = process.env.TAURI_ENV_PLATFORM ?? process.platform;
  const appConfig = target === 'windows' || target === 'win32' ? windows : tauri;
  const bench = mode === 'assets' || mode === 'memory' || mode === 'media-probe';
  const config =
    mode === 'assets'
      ? assets
      : mode === 'memory'
        ? memory
        : mode === 'media-probe'
          ? mediaProbe
          : appConfig;
  const security = config.app.security;
  const policy = 'devCsp' in security ? security.devCsp : security.csp;
  return {
    plugins: [
      svelte(),
      {
        name: 'booru-dev-csp',
        configureServer(server) {
          // Vite skips server.headers when returning 304 for a cached document.
          server.middlewares.use((_request, response, next) => {
            response.setHeader('Content-Security-Policy', policy);
            next();
          });
        },
      },
    ],
    clearScreen: false,
    server: {
      host: '127.0.0.1',
      port: 1420,
      strictPort: true,
      watch: { ignored: ['**/src-tauri/**'] },
    },
    build: {
      target: 'safari16.4',
      outDir: bench || mode === 'packaging' ? 'dist-' + mode : 'dist',
    },
  };
});
