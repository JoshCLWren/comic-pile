import assert from 'node:assert/strict';
import { accessSync, closeSync, constants, openSync, readFileSync, readdirSync, readSync, statSync } from 'node:fs';
import { dirname, join, resolve } from 'node:path';
import { pathToFileURL } from 'node:url';

// Vercel CLI serializes FileFsRef entries in .vc-config.json.filePathMap,
// relative to the project root, rather than copying them into the .func directory.
function* functionConfigs(directory) {
  for (const entry of readdirSync(directory, { withFileTypes: true })) {
    const path = join(directory, entry.name);
    if (entry.isDirectory()) yield* functionConfigs(path);
    else if (entry.name === '.vc-config.json') yield path;
  }
}

export function verifyPrebuilt(root = process.cwd()) {
  const output = join(root, '.vercel', 'output');
  for (const name of ['config.json', 'static/index.html']) {
    assert(statSync(join(output, name)).size > 0, `Empty prebuilt ${name}`);
  }
  const verified = [];
  for (const path of functionConfigs(join(output, 'functions'))) {
    const config = JSON.parse(readFileSync(path, 'utf8'));
    if (config.runtime !== 'executable' || config.handler !== 'executable') continue;
    const mapped = config.filePathMap?.[config.handler];
    assert.notEqual(mapped, '', 'Empty executable filePathMap entry');
    // resolve() validates the path representation at this I/O boundary.
    const binary = mapped === undefined ? join(dirname(path), config.handler) : resolve(root, mapped);
    assert(statSync(binary).isFile(), `Not a regular Rust function: ${binary}`);
    accessSync(binary, constants.X_OK);
    const fd = openSync(binary, 'r');
    try {
      const header = Buffer.alloc(20);
      assert.equal(readSync(fd, header, 0, header.length, 0), header.length, 'Truncated ELF header');
      assert(header.subarray(0, 6).equals(Buffer.from([0x7f, 0x45, 0x4c, 0x46, 2, 1])) && header.readUInt16LE(18) === 62, 'Expected x86_64 Linux ELF executable');
    } finally {
      closeSync(fd);
    }
    verified.push(binary);
  }
  assert(verified.length > 0, 'Prebuilt output has no executable Rust function');
  return verified;
}

if (process.argv[1] && import.meta.url === pathToFileURL(resolve(process.argv[1])).href) {
  for (const binary of verifyPrebuilt()) console.log(`Verified prebuilt Rust executable: ${binary}`);
}
