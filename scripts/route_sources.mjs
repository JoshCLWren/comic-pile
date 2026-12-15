/**
 * Read the Rust route registrations as one text, regardless of file layout.
 *
 * Routes are registered per family in `native/roll-service/src/routes/<family>.rs`
 * (`mount`) so adding a route edits only that family file. That mount table
 * is the single application route registry (#6754): the service ingress
 * (`native/roll-service/src/ingress.rs`) delegates `/api/*` requests directly to the inner
 * router built from it and registers only its narrow database-free
 * exceptions, so there is no second ingress registry to splice. The census
 * and guards parse `.route(...)` chains from text; this helper splices each
 * family's chain back into the router function it belongs to so those
 * parsers keep working on a single, self-contained source string.
 */
import {existsSync, readFileSync, readdirSync} from 'node:fs';
import path from 'node:path';

export const ROUTES_DIR = path.join('native', 'roll-service', 'src', 'routes');

/** `#[utoipa::path(method, path = "...")]` annotations and the fn each one documents. */
function handlerAnnotations(source) {
  return [...source.matchAll(/#\[utoipa::path\(\s*(\w+),\s*path\s*=\s*"([^"]+)"(?:(?!#\[utoipa::path)[\s\S])*?\)\]\s*(?:pub(?:\(crate\))?\s+)?(?:async\s+)?fn\s+(\w+)/g)];
}

// Translate only handlers actually registered by a mounted domain into
// the chain syntax consumed by the existing inventories. Never count a
// documentation-only annotation as proof of a live route.
function integratedMounts(dir, body) {
  return body.replace(/\.merge\(\s*(\w+)::contract_routes\(\)\.split_for_parts\(\)\.0,?\s*\)/g, (_, domain) => {
    const source = readFileSync(path.join(dir, '..', domain + '.rs'), 'utf8');
    const registration = /fn contract_routes\b[^{]*\{([\s\S]*?)\n\}/.exec(source)?.[1] ?? '';
    const groups = [...registration.matchAll(/\.routes\(\s*utoipa_axum::routes!\(([^)]*)\)/g)];
    const handlers = groups.flatMap(group => group[1].split(',').map(h => h.trim()).filter(Boolean));
    if (!handlers.length) throw new Error('No integrated routes in ' + domain);
    return handlers.map(entry => {
      // A shared path can register a sibling module's handler as
      // `crate::<module>::<handler>`; read its annotation from that module.
      // A handler kept in a child module of the domain is registered as
      // `<child>::<handler>` and read from `<domain>/<child>.rs`; the domain
      // re-exports it, so it is recorded as `<domain>::<handler>`.
      const sibling = /^crate::(\w+)::(\w+)$/.exec(entry);
      const child = sibling ? null : /^(\w+)::(\w+)$/.exec(entry);
      const [owner, handler] = sibling ? [sibling[1], sibling[2]] : child ? [domain, child[2]] : [domain, entry];
      const ownerSource = child
        ? readFileSync(path.join(dir, '..', domain, child[1] + '.rs'), 'utf8')
        : owner === domain ? source : readFileSync(path.join(dir, '..', owner + '.rs'), 'utf8');
      const operation = handlerAnnotations(ownerSource).find(match => match[3] === handler);
      if (!operation) throw new Error('Missing operation for ' + domain + '::' + entry);
      const [, method, route] = operation;
      return '.route("' + route + '", ' + method + '(' + owner + '::' + handler + '))';
    }).join('\n');
  });
}

/** Bodies of every `fn <name>` in the family files, joined. */
function familyBodies(root, fnName) {
  const dir = path.join(root, ROUTES_DIR);
  if (!existsSync(dir)) return '';
  const pattern = new RegExp(`fn ${fnName}\\b[^{]*\\{([\\s\\S]*?)\\n\\}\\n`);
  return readdirSync(dir)
    .filter(name => name.endsWith('.rs') && name !== 'mod.rs')
    .sort()
    .map(name => pattern.exec(readFileSync(path.join(dir, name), 'utf8'))?.[1] ?? '')
    .map(body => fnName === 'mount' ? integratedMounts(dir, body) : body)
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
