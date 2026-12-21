import { expect, it } from 'vitest';
import { app } from '../../src-tauri/tauri.conf.json';
import main from '../../src-tauri/capabilities/main.json';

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

it.each(['csp', 'devCsp'] as const)('limits %s to local resources and IPC', (name) => {
  const sources = new Set(["'none'", "'self'", 'ipc:', 'http://ipc.localhost']);
  const directives = app.security[name].split(';').map((rule) => rule.trim());
  expect(directives).toContain("default-src 'none'");
  expect(directives).toContain("script-src 'self'");
  expect(directives.filter((rule) => rule.startsWith('font-src'))).toEqual(["font-src 'self'"]);
  expect(directives).toContain("img-src 'self' booru-preview:");
  for (const directive of directives) {
    const [kind, ...values] = directive.split(/\s+/);
    for (const value of values) {
      if (name === 'devCsp' && kind === 'style-src' && value === "'unsafe-inline'") continue;
      if (name === 'devCsp' && kind === 'connect-src' && value === 'ws://127.0.0.1:1420') continue;
      if (kind === 'img-src' && value === 'booru-preview:') continue;
      expect(sources.has(value), directive).toBe(true);
    }
  }
});
