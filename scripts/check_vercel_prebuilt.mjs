import assert from 'node:assert/strict';
import {closeSync, lstatSync, openSync, readFileSync, readdirSync, readSync} from 'node:fs';
import {dirname, join, resolve} from 'node:path';
import {fileURLToPath} from 'node:url';

function findConfigs(directory) {
  return readdirSync(directory, {withFileTypes: true}).flatMap(entry => {
    const path = join(directory, entry.name);
    if (entry.isDirectory()) return findConfigs(path);
    return entry.isFile() && entry.name === '.vc-config.json' ? [path] : [];
  });
}

export function assertStandaloneNativeOutput(outputDir) {
  for (const path of ['config.json', 'static/index.html']) {
    const file = lstatSync(join(outputDir, path));
    assert(file.isFile() && file.size > 0, `Missing prebuilt output: ${path}`);
  }

  const configs = findConfigs(join(outputDir, 'functions')).map(path => ({
    path, config: JSON.parse(readFileSync(path, 'utf8')),
  }));
  const native = configs.filter(({config}) => config.runtime === 'executable');
  assert.equal(native.length, 1, 'Expected exactly one executable native function');
  const {path, config} = native[0];
  assert.equal(config.handler, 'executable', 'Unexpected native function handler');
  assert.equal(Object.keys(config.filePathMap ?? {}).length, 0,
    'Standalone native function must not depend on workspace filePathMap references');

  const executable = join(dirname(path), config.handler);
  const file = lstatSync(executable);
  assert(file.isFile() && (file.mode & 0o111) !== 0,
    'Native handler must be a materialized executable file');
  const header = Buffer.alloc(20);
  const fd = openSync(executable, 'r');
  try {
    assert.equal(readSync(fd, header, 0, header.length, 0), header.length,
      'Native handler has a truncated ELF header');
  } finally {
    closeSync(fd);
  }
  assert(header.subarray(0, 4).equals(Buffer.from([0x7f, 0x45, 0x4c, 0x46]))
    && header[4] === 2 && header[5] === 1 && header.readUInt16LE(18) === 62,
  'Native handler must be an x86-64 Linux ELF binary');
  return executable;
}

if (process.argv[1] && resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  console.log(`Verified standalone native function: ${assertStandaloneNativeOutput(process.argv[2] ?? '.vercel/output')}`);
}
