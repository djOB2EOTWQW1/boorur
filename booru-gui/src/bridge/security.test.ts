import { mkdtemp, rm } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { createServer, type ViteDevServer } from 'vite';
import { afterEach, expect, it, vi } from 'vitest';
import { app } from '../../src-tauri/tauri.conf.json';
import windows from '../../src-tauri/tauri.windows.conf.json';
import main from '../../src-tauri/capabilities/main.json';

afterEach(() => {
  vi.unstubAllEnvs();
});

it('grants only fullscreen access to the local main window', () => {
  expect(app.security.capabilities).toEqual(['main']);
  expect(main.identifier).toBe('main');
  expect(main.windows).toEqual(['main']);
  expect(main).not.toHaveProperty('remote');
  expect([...main.permissions].sort()).toEqual([
    'core:window:allow-is-fullscreen',
    'core:window:allow-set-fullscreen',
  ]);
});

it.each([
  ['base', 'csp', app.security.csp, 'booru-preview:'],
  ['base', 'devCsp', app.security.devCsp, 'booru-preview:'],
  ['Windows', 'csp', windows.app.security.csp, 'http://booru-preview.localhost'],
  ['Windows', 'devCsp', windows.app.security.devCsp, 'http://booru-preview.localhost'],
])('limits %s %s to local resources and IPC', (_platform, name, policy, preview) => {
  expectLocalPolicy(policy, preview, name === 'devCsp');
});

it.each([
  ['windows', 'http://booru-preview.localhost'],
  ['linux', 'booru-preview:'],
  [undefined, process.platform === 'win32' ? 'http://booru-preview.localhost' : 'booru-preview:'],
])('serves the development CSP for Tauri target %s', async (platform, preview) => {
  vi.stubEnv('TAURI_ENV_PLATFORM', platform);
  expectLocalPolicy(await vitePolicy('development'), preview, true);
});

it.each([
  ['assets', "img-src 'self' asset:"],
  ['memory', "img-src 'self' booru-preview:"],
  ['media-probe', 'img-src booru-probe:'],
])('keeps the %s stand image policy on a Windows target', async (mode, imageRule) => {
  vi.stubEnv('TAURI_ENV_PLATFORM', 'windows');
  const policy = await vitePolicy(mode);
  expect(directives(policy).filter((rule) => rule.startsWith('img-src '))).toEqual([imageRule]);
});

async function vitePolicy(mode: string) {
  const root = fileURLToPath(new URL('../../', import.meta.url));
  const cacheDir = await mkdtemp(join(tmpdir(), 'booru-csp-'));
  let server: ViteDevServer | undefined;
  try {
    server = await createServer({
      root,
      mode,
      cacheDir,
      optimizeDeps: { noDiscovery: true, include: [] },
      server: { port: 0, hmr: false, watch: null },
    });
    await server.listen();
    const address = server.httpServer?.address();
    if (!address || typeof address === 'string') throw new Error('Vite did not bind a TCP port');
    const url = `http://127.0.0.1:${address.port}/`;
    const response = await fetch(url);
    await response.arrayBuffer();
    expect(response.status).toBe(200);
    const policy = response.headers.get('content-security-policy');
    const etag = response.headers.get('etag');
    if (!policy || !etag) throw new Error('Vite did not send CSP and ETag headers');

    const cached = await fetch(url, { headers: { 'If-None-Match': etag } });
    expect(cached.status).toBe(304);
    expect(cached.headers.get('content-security-policy')).toBe(policy);
    return policy;
  } finally {
    await server?.close();
    await rm(cacheDir, { recursive: true, force: true });
  }
}

function directives(policy: string) {
  return policy.split(';').map((rule) => rule.trim());
}

function expectLocalPolicy(policy: string, preview: string, dev: boolean) {
  const sources = new Set(["'none'", "'self'", 'ipc:', 'http://ipc.localhost']);
  const rules = directives(policy);
  expect(rules).toContain("default-src 'none'");
  expect(rules).toContain("script-src 'self'");
  expect(rules.filter((rule) => rule.startsWith('font-src '))).toEqual(["font-src 'self'"]);
  expect(rules.filter((rule) => rule.startsWith('img-src '))).toEqual([
    `img-src 'self' ${preview}`,
  ]);
  expect(rules.filter((rule) => rule.startsWith('media-src '))).toEqual([`media-src ${preview}`]);
  for (const rule of rules) {
    const [kind, ...values] = rule.split(/\s+/);
    for (const value of values) {
      if (dev && kind === 'style-src' && value === "'unsafe-inline'") continue;
      if (dev && kind === 'connect-src' && value === 'ws://127.0.0.1:1420') continue;
      if ((kind === 'img-src' || kind === 'media-src') && value === preview) continue;
      expect(sources.has(value), rule).toBe(true);
    }
  }
}
