/**
 * Read the Rust route registrations as one text, regardless of file layout.
 *
 * Routes are registered per family in `native/roll-service/src/routes/<family>.rs`
 * (`mount`) so adding a route edits only that family file. That mount table
 * is the single application route registry (#6754): the Vercel entry
 * (`api/native_api.rs`) delegates `/api/*` requests directly to the inner
 * router built from it and registers only its narrow database-free
 * exceptions, so there is no second ingress registry to splice. The census
 * and guards parse `.route(...)` chains from text; this helper splices each
 * family's chain back into the router function it belongs to so those
 * parsers keep working on a single, self-contained source string.
 */
import {existsSync, readFileSync, readdirSync} from 'node:fs';
import path from 'node:path';

export const ROUTES_DIR = path.join('native', 'roll-service', 'src', 'routes');

/** Bodies of every `fn <name>` in the family files, joined. */
function familyBodies(root, fnName) {
  const dir = path.join(root, ROUTES_DIR);
  if (!existsSync(dir)) return '';
  const pattern = new RegExp(`fn ${fnName}\\b[^{]*\\{([\\s\\S]*?)\\n\\}\\n`);
  return readdirSync(dir)
    .filter(name => name.endsWith('.rs') && name !== 'mod.rs')
    .sort()
    .map(name => pattern.exec(readFileSync(path.join(dir, name), 'utf8'))?.[1] ?? '')
    .join('\n');
}

function splice(source, fnPattern, bodies) {
  if (!bodies) return source;
  const decl = fnPattern.exec(source);
  if (!decl) return source;
  const marker = 'Router::new()';
  const at = source.indexOf(marker, decl.index);
  return at === -1 ? source : source.slice(0, at + marker.length) + '\n' + bodies + '\n' + source.slice(at + marker.length);
}

/** `native/roll-service/src/lib.rs` with every family `mount` chain spliced into `router`. */
export function readInnerRouterSource(root, relative = path.join('native', 'roll-service', 'src', 'lib.rs')) {
  return splice(readFileSync(path.join(root, relative), 'utf8'), /pub fn router\(/, familyBodies(root, 'mount'));
}
