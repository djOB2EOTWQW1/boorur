import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { copyFile, mkdir, mkdtemp, readFile, realpath, rename, rm, writeFile } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { basename, join, resolve } from 'node:path';
import test from 'node:test';
import { publishManifest, verifyManifest } from './acceptance-artifact.mjs';

const revision = 'a'.repeat(64);

async function fixture(t) {
  const parent = await mkdtemp(join(tmpdir(), 'boorur-acceptance-'));
  t.after(() => rm(parent, { recursive: true, force: true }));
  const root = join(parent, 'first directory');
  await mkdir(join(root, 'locks'), { recursive: true });
  await mkdir(join(root, 'inputs'));
  const build = {
    revision,
    scenario: 'stand',
    mode: 'bridge-offline',
    features: ['bridge-offline'],
    version: '0.1.9',
    tools: { rustc: 'rustc', cargo: 'cargo', node: 'node', npm: 'npm', tauri: 'tauri' },
    binary: 'gui',
    locks: { cargo: 'locks/Cargo.lock', npm: 'locks/package-lock.json' },
    config: 'inputs/config.json',
    inputs: ['inputs/config.json', 'inputs/frontend.js'],
  };
  for (const path of [build.binary, ...Object.values(build.locks), ...build.inputs]) {
    await writeFile(join(root, path), path);
  }
  return { root, manifest: join(root, 'manifest.json'), build };
}

test('verified binary path follows the whole run directory after a move', async (t) => {
  const { root, manifest, build } = await fixture(t);
  await publishManifest(manifest, build);
  const moved = `${root} перемещён`;
  await rename(root, moved);
  assert.equal(await verifyManifest(join(moved, 'manifest.json'), revision, 'stand'), await realpath(join(moved, 'gui')));
});

test('a different revision or scenario cannot reuse a verified binary', async (t) => {
  const { manifest, build } = await fixture(t);
  await publishManifest(manifest, build);
  await assert.rejects(verifyManifest(manifest, 'b'.repeat(64), 'stand'), /Wrong source revision/);
  await assert.rejects(verifyManifest(manifest, revision, 'search'), /Wrong source revision/);
});

test('a changed binary, lock file or external input stops verification', async (t) => {
  const { root, manifest, build } = await fixture(t);
  await publishManifest(manifest, build);
  for (const path of [build.binary, build.locks.cargo, ...build.inputs]) {
    await writeFile(join(root, path), 'changed');
    await assert.rejects(verifyManifest(manifest, revision, 'stand'), /SHA-256 mismatch/);
    await writeFile(join(root, path), path);
  }
});

test('missing files and paths outside the run prevent publication', async (t) => {
  const { root, manifest, build } = await fixture(t);
  await assert.rejects(publishManifest(manifest, { ...build, binary: '../other/gui' }), /Invalid relative/);
  await rm(join(root, build.binary));
  await assert.rejects(publishManifest(manifest, build), { code: 'ENOENT' });
  await assert.rejects(readFile(manifest), { code: 'ENOENT' });
});

test('a second publication preserves the first manifest', async (t) => {
  const { manifest, build } = await fixture(t);
  await publishManifest(manifest, build);
  await assert.rejects(publishManifest(manifest, { ...build, revision: 'b'.repeat(64) }), { code: 'EEXIST' });
  await verifyManifest(manifest, revision, 'stand');
});

const ciBinary = process.env.BOORU_ACCEPTANCE_CI_BINARY;
if (ciBinary) {
  test('the ordinary Tauri binary built by Checks verifies as a run copy', async (t) => {
    const { root, manifest, build } = await fixture(t);
    const gitRevision = process.env.BOORU_ACCEPTANCE_SOURCE_SHA ??
      execFileSync('git', ['rev-parse', 'HEAD'], { encoding: 'utf8' }).trim();
    const binary = basename(ciBinary);
    const details = JSON.parse(await readFile('booru-gui/package.json', 'utf8'));
    await copyFile(resolve(ciBinary), join(root, binary));
    await copyFile('Cargo.lock', join(root, build.locks.cargo));
    await copyFile('booru-gui/package-lock.json', join(root, build.locks.npm));
    await publishManifest(manifest, {
      ...build, binary, revision: gitRevision, version: details.version,
      scenario: 'regular', mode: 'regular', features: [], config: null, inputs: [],
    });
    assert.equal(await verifyManifest(manifest, gitRevision, 'regular'), await realpath(join(root, binary)));
  });
}
