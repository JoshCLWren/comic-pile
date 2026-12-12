#!/usr/bin/env node
/**
 * pnpm pre-hook: make sure the generated API files exist before the frontend
 * builds, typechecks or tests. openapi.ts and nativeV2Client.ts are gitignored
 * build outputs rendered from the committed snapshot openapi.json (#6751).
 *
 * Normal checkout: delegate to scripts/generate_api_artifacts.mjs --ensure,
 * which uses Node only and never needs cargo.
 * Vercel upload: root scripts/ is excluded by .vercelignore, so the deploy
 * workflow pre-generates the files and this hook only verifies them.
 */
import {existsSync} from 'node:fs';
import path from 'node:path';
import {spawnSync} from 'node:child_process';
import {fileURLToPath} from 'node:url';

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '../..');
const generator = path.join(root, 'scripts/generate_api_artifacts.mjs');

if (existsSync(generator)) {
  const result = spawnSync(process.execPath, [generator, '--ensure'], {cwd: root, stdio: 'inherit'});
  process.exit(result.status ?? 1);
}

const required = ['openapi.json', 'openapi.ts', 'nativeV2Client.ts'].map((f) => path.join(root, 'frontend/src/generated', f));
const missing = required.filter((f) => !existsSync(f));
if (missing.length > 0) {
  console.error(`Generated API files are missing and the generator is not uploaded:\n  ${missing.join('\n  ')}`);
  process.exit(1);
}
console.log('Using pre-generated API files (generator not present in this upload).');
