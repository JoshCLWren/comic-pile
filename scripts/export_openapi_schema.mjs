#!/usr/bin/env node
/**
 * Compatibility entrypoint for the retired Python-merged OpenAPI exporter.
 *
 * The canonical API snapshot is now exported from the Rust router by
 * `scripts/generate_api_artifacts.mjs` (#6766). This shim preserves the old
 * `--check` contract used by existing factory pre-push guards until they are
 * updated to call `pnpm run check:api-contract`.
 */
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import {fileURLToPath} from 'node:url';
import {
  ROOT,
  SNAPSHOT,
  checkSnapshot,
  renderSnapshotFromRust,
} from './generate_api_artifacts.mjs';

export function main(argv = process.argv.slice(2), {root = ROOT} = {}) {
  const args = new Set(argv);
  const outIndex = argv.indexOf('--output');
  const output = outIndex !== -1 ? argv[outIndex + 1] : null;
  if (outIndex !== -1 && !output) {
    console.error('Missing value for --output');
    return 2;
  }

  if (args.has('--check')) {
    const tmp = fs.mkdtempSync(path.join(os.tmpdir(), 'comic-pile-contract-'));
    try {
      return checkSnapshot(renderSnapshotFromRust(root, tmp), root);
    } finally {
      fs.rmSync(tmp, {recursive: true, force: true});
    }
  }

  const target = path.resolve(root, output ?? SNAPSHOT);
  fs.mkdirSync(path.dirname(target), {recursive: true});
  fs.writeFileSync(target, renderSnapshotFromRust(root), 'utf8');
  console.log(`Wrote API snapshot from the Rust router: ${path.relative(root, target) || target}`);
  return 0;
}

if (process.argv[1] && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  process.exit(main());
}
