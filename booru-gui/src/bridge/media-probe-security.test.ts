import { existsSync, readFileSync } from 'node:fs';
import { describe, expect, test } from 'vitest';
import regular from '../../src-tauri/tauri.conf.json';

describe('media probe isolation', () => {
  test('uses a separate release configuration without asset or shell access', () => {
    const name = new URL('../../src-tauri/media-probe.json', import.meta.url);
    expect(existsSync(name)).toBe(true);
    const probe = JSON.parse(readFileSync(name, 'utf8'));
    expect(probe.build.frontendDist).toBe('../dist-media-probe');
    expect(probe.app.security.capabilities).toEqual(['main']);
    expect(probe.app.security.assetProtocol).toBeUndefined();
    expect(probe.app.security.csp).toContain('booru-probe:');
    expect(regular.app.security.csp).not.toContain('booru-probe:');
  });
});
