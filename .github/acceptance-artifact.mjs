import { createHash, randomUUID } from 'node:crypto';
import { createReadStream } from 'node:fs';
import { link, lstat, readFile, realpath, unlink, writeFile } from 'node:fs/promises';
import { dirname, relative, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';

const sha256 = /^[a-f0-9]{64}$/;
const modes = new Map([
  ['regular', 'regular'],
  ...['search', 'library', 'personalization', 'diagnostics', 'maintenance', 'manual',
    'diagnostics-manual', 'stand'].map((scenario) => [scenario, 'bridge-offline']),
]);

function artifactPath(root, path) {
  if (typeof path !== 'string' || path.includes('\\') || path.includes(':') ||
      path.split('/').some((part) => !part || part === '.' || part === '..')) {
    throw new Error(`Invalid relative artifact path: ${path}`);
  }
  return resolve(root, path);
}

async function digest(root, path) {
  const file = artifactPath(root, path);
  const resolved = await realpath(file);
  if (relative(resolved, file) !== '' || !(await lstat(file)).isFile()) {
    throw new Error(`Expected a regular file in the run directory: ${path}`);
  }
  const hash = createHash('sha256');
  for await (const chunk of createReadStream(file)) hash.update(chunk);
  return hash.digest('hex');
}

function checkBuild(build) {
  if (!sha256.test(build.revision) || !modes.has(build.scenario) ||
      modes.get(build.scenario) !== build.mode ||
      !Array.isArray(build.features) ||
      JSON.stringify(build.features) !== JSON.stringify(build.mode === 'regular' ? [] : ['bridge-offline'])) {
    throw new Error('Invalid source revision, scenario or build mode');
  }
  for (const value of [build.version, ...['rustc', 'cargo', 'node', 'npm', 'tauri'].map((tool) => build.tools?.[tool])]) {
    if (typeof value !== 'string' || !value.trim()) throw new Error('Missing build or tool version');
  }
  if (!Array.isArray(build.inputs) || (build.config !== null && !build.inputs.includes(build.config))) {
    throw new Error('Missing build inputs or configuration');
  }
}

function files(build) {
  if (build.locks?.cargo !== 'locks/Cargo.lock' || build.locks?.npm !== 'locks/package-lock.json') {
    throw new Error('Missing Rust or npm lock file');
  }
  const paths = [build.binary, build.locks.cargo, build.locks.npm, ...build.inputs];
  if (new Set(paths).size !== paths.length) throw new Error('Duplicate artifact paths');
  return paths;
}

export async function publishManifest(manifest, build) {
  checkBuild(build);
  const root = await realpath(dirname(manifest));
  const hashes = Object.create(null);
  for (const path of files(build)) hashes[path] = await digest(root, path);
  const pending = resolve(root, `.manifest-${randomUUID()}.tmp`);
  await writeFile(pending, `${JSON.stringify({ version: 1, build, hashes }, null, 2)}\n`, { flag: 'wx' });
  try {
    await link(pending, manifest);
  } finally {
    await unlink(pending);
  }
}

export async function verifyManifest(manifest, revision, scenario) {
  const { version, build, hashes } = JSON.parse(await readFile(manifest, 'utf8'));
  if (version !== 1 || !build || !hashes) throw new Error('Unsupported or incomplete manifest');
  checkBuild(build);
  if (build.revision !== revision || build.scenario !== scenario) {
    throw new Error(`Wrong source revision or scenario: expected ${revision} ${scenario}, found ${build.revision} ${build.scenario}`);
  }
  const root = await realpath(dirname(manifest));
  for (const path of files(build)) {
    if (!Object.hasOwn(hashes, path) || await digest(root, path) !== hashes[path]) {
      throw new Error(`SHA-256 mismatch: ${path}`);
    }
  }
  return artifactPath(root, build.binary);
}

async function main([command, manifest, input, scenario]) {
  if (command === 'record' && manifest && input && !scenario) {
    await publishManifest(manifest, JSON.parse(await readFile(input, 'utf8')));
  } else if (command === 'verify' && manifest && input && scenario) {
    process.stdout.write(`${await verifyManifest(manifest, input, scenario)}\n`);
  } else {
    throw new Error('Usage: acceptance-artifact.mjs record MANIFEST BUILD.json | verify MANIFEST REVISION SCENARIO');
  }
}

if (process.argv[1] && resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  main(process.argv.slice(2)).catch((error) => {
    console.error(error.message);
    process.exitCode = 1;
  });
}
