#!/usr/bin/env node
/**
 * Final legacy-route guard for the API cutover (#5958).
 *
 * The live route census check (generate_live_route_census.mjs --check) guards new first-party callers and inner-router
 * registrations. This guard covers the remaining deployment surfaces it does
 * not inspect: the Vercel ingress router (built in
 * `native/roll-service/src/ingress.rs`; the `api/native_api.rs` entry file
 * is only a dispatch shim into it, #6896 — and the reviewed static catch-all
 * in `vercel.json`, #6752), which delegates `/api/*` to the one inner router
 * (#6754), route-fragment operations, fragment-declared crons and retired
 * rewrite sources. A legacy METHOD/path may exist only while it is
 * still owned by an open migration in the generated
 * retirement allowlist (`GET /api/metrics` is the documented infrastructure
 * exemption). When the last owner lands, the allowlist empties and this guard
 * rejects every registered v1/unversioned application endpoint automatically.
 *
 * Usage:
 *   node scripts/check_final_legacy_route_guard.mjs [--root DIR]
 */
import {existsSync, readFileSync, readdirSync} from 'node:fs';
import path from 'node:path';
import {fileURLToPath} from 'node:url';

import {readInnerRouterSource} from './route_sources.mjs';
import {generate as generateCensus} from './generate_live_route_census.mjs';

const HERE = path.dirname(fileURLToPath(import.meta.url));
export const DEFAULT_ROOT = path.resolve(HERE, '..');
export const INNER_ROUTER = 'native/roll-service/src/lib.rs';
export const INGRESS_ROUTER = 'native/roll-service/src/ingress.rs';
export const FRAGMENT_DIR = 'docs/api/route-fragments';
export const INFRA_EXEMPTION = 'GET /api/metrics';
const VERBS = ['get', 'post', 'put', 'patch', 'delete'];

/** True for v1 and bare-domain application paths; v2 and /api/metrics are not legacy. */
export function isLegacyPath(pathname) {
  if (pathname === '/api/metrics') return false; // documented operational exemption
  return pathname.startsWith('/api/v1/')
    || /^\/api\/[^v/]/.test(pathname)
    || /^\/api\/v[^12]/.test(pathname);
}

export const routeKey = (method, pathname) => `${method} ${pathname}`;

/** Match a concrete fragment path against a registered parameterized pattern. */
export function registeredPathMatches(pattern, pathname) {
  const source = String(pattern).split(/(\{[^}]+\})/).map(part => (
    part.startsWith('{') && part.endsWith('}')
      ? '[^/]+'
      : part.replace(/[.*+?^${}()|[\]\\]/g, '\\$&')
  )).join('');
  return new RegExp(`^${source}$`).test(pathname);
}

/**
 * Normalize a generated Vercel `src` regex into a concrete pathname so the
 * legacy classifier and the retirement allowlist can reason about it. Vercel
 * anchors and escaped punctuation are removed, and regex parameter groups
 * collapse to one concrete segment (`/api/v1/thing/([^/]+)` -> `/api/v1/thing/1`).
 */
export function ingressSrcToPath(src) {
  const normalized = String(src ?? '')
    .replace(/^\^/, '')
    .replace(/\$$/, '')
    .replace(/\\([^dwsDWS])/g, '$1')
    .replace(/\([^)]*\)/g, '1');
  return normalized.startsWith('/') ? normalized : `/${normalized}`;
}

/** Extract registered METHOD/path pairs from an axum router's source text. */
export function parseRegisteredRoutes(source) {
  // Unit tests contain fixture routes and intentional negative probes; they
  // are not production registrations. Match the test module declaration rather
  // than a bare attribute: both routers have an early #[cfg(test)] task-local.
  const testModule = /\n\s*#\[cfg\(test\)\]\s*\n\s*mod tests\b/.exec(source);
  let production = testModule ? source.slice(0, testModule.index) : source;
  const routerDecl = /\bfn (?:router|app)\s*\(/.exec(production);
  if (routerDecl) production = production.slice(routerDecl.index);
  const routes = [];
  const routePattern = /\.route\(\s*"([^"]+)"\s*,/g;
  let match;
  while ((match = routePattern.exec(production)) !== null) {
    const next = production.indexOf('.route(', routePattern.lastIndex);
    const segment = production.slice(routePattern.lastIndex, next === -1 ? production.length : next);
    const methods = VERBS.filter(verb => new RegExp(`\\b${verb}\\s*\\(`).test(segment));
    for (const method of methods) routes.push({method: method.toUpperCase(), path: match[1]});
  }
  return routes;
}

function readJson(root, relative) {
  return JSON.parse(readFileSync(path.join(root, relative), 'utf8'));
}

/**
 * The legacy routes still permitted while their owners are open.
 *
 * Derived in memory from the live router plus the curated dispositions
 * (docs/api/v1-route-dispositions.json); nothing generated is committed. Only
 * routes with a specific owner issue are permitted, so a newly registered v1
 * route without a curated owner fails here.
 */
export function allowedLegacyKeys(root) {
  const {allowlist} = generateCensus(root);
  return new Set([
    INFRA_EXEMPTION,
    ...allowlist.entries
      .filter(entry => (entry.version === 'v1' || entry.version === 'unversioned')
        && Number.isInteger(entry.owner_issue) && entry.needs_owner_issue === false)
      .map(entry => routeKey(entry.method, entry.path)),
  ]);
}

/**
 * Validate router, ingress and fragment surfaces.
 *
 * @param {string} root Repository or fixture root.
 * @param {Set<string>} [allowed] Permitted legacy METHOD/path keys (defaults to the derived allowlist).
 * @returns {string[]} Sorted, human-readable guard violations.
 */
export function collectViolations(root = DEFAULT_ROOT, allowed = allowedLegacyKeys(root)) {
  const violations = [];

  const innerRoutes = parseRegisteredRoutes(readInnerRouterSource(root, INNER_ROUTER));
  // #6754: the Vercel entrypoint delegates every `/api/*` request to the
  // inner router and registers only its narrow database-free exceptions, so
  // the deployed ingress surface is those explicit registrations plus the
  // inner `/api/` registrations. Inner-only non-`/api` routes (the
  // standalone `GET /health`) are deliberately not exposed there.
  const ingressRoutes = [
    ...parseRegisteredRoutes(readFileSync(path.join(root, INGRESS_ROUTER), 'utf8')),
    ...innerRoutes.filter(route => route.path.startsWith('/api/')),
  ];
  const routers = [
    [INNER_ROUTER, innerRoutes],
    [INGRESS_ROUTER, ingressRoutes],
  ];
  const registered = new Map();
  for (const [label, routes] of routers) {
    const keys = new Set();
    for (const {method, path: pathname} of routes) {
      if (!isLegacyPath(pathname)) continue;
      const key = routeKey(method, pathname);
      keys.add(key);
      if (!allowed.has(key)) {
        violations.push(`${label}: registered legacy application endpoint ${key}`);
      }
    }
    registered.set(label, keys);
  }
  // Inner/ingress parity: a legacy alias must be reachable on both surfaces
  // while it is still owned. Since #6754 the two surfaces share the one
  // registry by delegation, so this also catches an inner `/api/` route
  // somehow escaping the delegated surface.
  for (const key of allowed) {
    if (key === INFRA_EXEMPTION) continue;
    for (const [label, keys] of registered) {
      if (!keys.has(key)) violations.push(`${label}: allowlisted legacy route ${key} is not registered`);
    }
  }

  const fragmentDir = path.join(root, FRAGMENT_DIR);
  const allRegistered = routers.flatMap(([, routes]) => routes);
  const retiredSources = [];
  for (const name of readdirSync(fragmentDir).sort()) {
    if (!name.endsWith('.json')) continue;
    const fragment = readJson(root, path.join(FRAGMENT_DIR, name));
    for (const operation of Array.isArray(fragment.operations) ? fragment.operations : []) {
      // Decode fragment JSON at the I/O boundary; isLegacyPath sees a domain string.
      const pathname = String(operation?.path ?? '');
      if (!isLegacyPath(pathname)) continue;
      const key = routeKey(String(operation?.method ?? '').toUpperCase(), pathname);
      if (!allowed.has(key)) {
        // A custom-method fragment path can be served by an explicitly
        // registered dispatcher pattern (e.g. #5707/#5709 thread actions).
        const dispatched = allRegistered.some(route => (
          route.method === operation.method && registeredPathMatches(route.path, operation.path)
        ));
        if (!dispatched) {
          violations.push(`${FRAGMENT_DIR}/${name}: legacy fragment operation ${key}`);
        }
      }
    }
    const generation = fragment.vercel_generation || {};
    for (const cron of Array.isArray(generation.crons) ? generation.crons : []) {
      const pathname = String(cron?.path ?? '');
      if (isLegacyPath(pathname)) {
        violations.push(`${FRAGMENT_DIR}/${name}: legacy cron target ${pathname}`);
      }
    }
    for (const src of Array.isArray(generation.retired_rewrite_srcs) ? generation.retired_rewrite_srcs : []) {
      retiredSources.push({fragment: name, src});
    }
  }
  // A retired rewrite source must no longer be reachable on either router or
  // declared by a live fragment operation.
  const allRouterPaths = routers.flatMap(([, routes]) => routes.map(route => route.path));
  for (const {fragment, src} of retiredSources) {
    let regex;
    try {
      regex = new RegExp(`^(?:${src})$`);
    } catch {
      violations.push(`${FRAGMENT_DIR}/${fragment}: invalid retired rewrite src ${src}`);
      continue;
    }
    if (allRouterPaths.some(pathname => regex.test(pathname.replace(/\{[^}]+\}/g, '1')))) {
      violations.push(`${FRAGMENT_DIR}/${fragment}: retired rewrite src ${src} is still registered`);
    }
  }

  // Vercel ingress is the deployed API surface. `vercel.json` is a reviewed
  // source config (#6752) whose single API catch-all forwards everything to
  // the Rust ingress router checked above, so retirement is enforced on the
  // router registrations themselves; any explicit API src a future edit adds
  // back is rejected here when it names an unowned legacy application path.
  const vercelFile = path.join(root, 'vercel.json');
  if (existsSync(vercelFile)) {
    const deployed = JSON.parse(readFileSync(vercelFile, 'utf8'));
    for (const route of Array.isArray(deployed.routes) ? deployed.routes : []) {
      const pathname = ingressSrcToPath(route?.src);
      if (!isLegacyPath(pathname)) continue;
      const methods = Array.isArray(route.methods) && route.methods.length
        ? route.methods.map(method => String(method).toUpperCase())
        : ['GET'];
      if (methods.every(method => allowed.has(routeKey(method, pathname)))) continue;
      violations.push(`vercel.json: registered legacy ingress ${methods[0]} ${pathname}`);
    }
  }
  return violations.sort();
}

export function main(argv = process.argv.slice(2)) {
  let root = DEFAULT_ROOT;
  for (let index = 0; index < argv.length; index += 1) {
    if (argv[index] === '--root') root = path.resolve(argv[++index]);
    else throw new Error(`unknown argument: ${argv[index]}`);
  }
  const violations = collectViolations(root);
  if (violations.length) {
    console.error('final legacy route guard failed:');
    for (const violation of violations) console.error(`  - ${violation}`);
    return 1;
  }
  console.log('Verified final legacy route guard: no unowned v1/unversioned endpoints');
  return 0;
}

if (process.argv[1] && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  process.exit(main());
}
