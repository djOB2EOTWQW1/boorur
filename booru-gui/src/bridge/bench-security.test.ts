import { expect, it } from 'vitest';
import base from '../../src-tauri/tauri.conf.json';
import packaging from '../../src-tauri/packaging.json';
import assets from '../../src-tauri/assets.json';
import memory from '../../src-tauri/memory.json';

it('keeps asset access opt-in with an empty static scope', () => {
  expect(base.app.security).not.toHaveProperty('assetProtocol');
  expect(memory.app.security).not.toHaveProperty('assetProtocol');
  expect(assets.app.security.assetProtocol).toEqual({ scope: [] });
});

it.each(['csp', 'devCsp'] as const)('only adds the selected image source to %s', (key) => {
  const original = base.app.security[key]
    .replace("img-src 'self' booru-preview:", "img-src 'self'")
    .replace('; media-src booru-preview:', '')
    .replace("; font-src 'self'", '');
  expect(packaging.app.security[key]).toBe(original);
  for (const [config, source] of [
    [assets, 'asset:'],
    [memory, 'booru-preview:'],
  ] as const) {
    expect(config.app.security[key]).toBe(
      original.replace("img-src 'self'", "img-src 'self' " + source),
    );
    expect(config.app.security).not.toHaveProperty('capabilities');
  }
});
