#!/usr/bin/env node
/**
 * Static Vercel routing contract (#6752).
 *
 * `vercel.json` is now an ordinary reviewed source config, not a bot-owned
 * generated artifact. Vercel forwards every API request to the single
 * native Rust function (`api/native_api.rs`) through exactly one catch-all
 * rewrite; Axum owns routing, middleware and JSON 404/405 behaviour. This
 * checker proves the equivalence that let 16 redundant explicit API
 * rewrites be deleted: every operation in the derived catalogue (fragments
 * plus residual baseline, see scripts/route_inventory.mjs) resolves to
 * that one catch-all for every HTTP method, no explicit API route shadows
 * it, and the public/static configuration around it (cron release-sync,
 * regions, builds, security/cache headers, noindex, SPA deep links) is
 * preserved verbatim in structure.
 *
 * The SPA prerender-shell route (`dest: "/$1.html"`) is the one other
 * hand-committed enumeration: `vercel.json` is static config, so its path
 * list cannot be generated at deploy time. Instead the expected `src` is
 * derived from the frontend route declarations
 * (`frontend/src/routes/routeDeclarations.ts`: every non-parameterized
 * route plus the retired legacy prefixes) and this checker fails with the
 * exact expected `src` when they drift — the hand edit stays one
 * copy-pasted regex. A generic `/(.*)` → `/$1.html` fallback is not used:
 * it would also capture asset/API-adjacent paths and its continue/
 * filesystem semantics cannot be verified against Vercel locally.
 *
 * Usage: node scripts/check_static_vercel_routing.mjs [--root DIR]
 */
import {readFileSync} from 'node:fs';
import path from 'node:path';
import {fileURLToPath} from 'node:url';
import {deriveInventory} from './route_inventory.mjs';
import {spaPrerenderSrc} from '../frontend/src/routes/routeDeclarations.ts';

export const SPA_PRERENDER_DEST = '/$1.html';
export const EXPECTED_SPA_PRERENDER_SRC = spaPrerenderSrc();

export const API_CATCH_ALL_SRC = '/api(?:/.*)?';
export const RUST_DEST = '/api/native_api.rs';
const RUST_BUILD_SRC = 'api/native_api.rs';
const STATIC_BUILD_SRC = 'package.json';

/** Whether a value parsed from JSON is a string, without runtime typeof narrowing. */
export function isString(value) {
  return Object.prototype.toString.call(value) === '[object String]';
}

/** Whether a value parsed from JSON is a plain object. */
function isObject(value) {
  return value !== null && Object.prototype.toString.call(value) === '[object Object]';
}

export function isApiRouteSrc(src) {
  return isString(src)
    && (src === API_CATCH_ALL_SRC || src.startsWith('/api/') || src.startsWith('^/api/'));
}

function concretePath(operationPath) {
  return String(operationPath).replace(/\{[^}]+\}/g, '1');
}

export function catchAllMatches(src, methodPath) {
  return new RegExp(`^(?:${src})$`).test(methodPath);
}

/**
 * Validate one parsed vercel.json document against the static contract.
 *
 * @param {object} config Parsed vercel.json.
 * @param {object[]} operations Derived catalogue operations (all buckets).
 * @returns {string[]} Sorted failure messages; empty when valid.
 */
export function checkVercelConfig(config, operations = []) {
  const failures = [];
  const routes = Array.isArray(config?.routes) ? config.routes : [];
  if (!Array.isArray(config?.routes)) failures.push('vercel.json must define a routes array');

  const builds = Array.isArray(config?.builds) ? config.builds : [];
  const rustBuilds = builds.filter(build => build?.use === '@vercel/rust');
  if (rustBuilds.length !== 1 || rustBuilds[0]?.src !== RUST_BUILD_SRC) {
    failures.push(`vercel.json must contain exactly one @vercel/rust build of ${RUST_BUILD_SRC}`);
  }
  const staticBuilds = builds.filter(build => build?.use === '@vercel/static-build');
  if (staticBuilds.length !== 1 || staticBuilds[0]?.src !== STATIC_BUILD_SRC) {
    failures.push(`vercel.json must contain exactly one @vercel/static-build build of ${STATIC_BUILD_SRC}`);
  }
  if (JSON.stringify(config?.regions ?? null) !== JSON.stringify(['cle1'])) {
    failures.push('vercel.json regions must remain ["cle1"]');
  }
  const crons = Array.isArray(config?.crons) ? config.crons : [];
  if (JSON.stringify(crons) !== JSON.stringify([{path: '/api/v2/cron/release-sync', schedule: '0 9 * * *'}])) {
    failures.push('vercel.json crons must remain exactly the release-sync cron');
  }

  const apiRoutes = routes.filter(route => isApiRouteSrc(route?.src));
  if (apiRoutes.length !== 1) {
    failures.push(`vercel.json must contain exactly one API route (the static catch-all), found ${apiRoutes.length}`);
  }
  const catchAll = apiRoutes[0];
  if (catchAll) {
    if (catchAll.src !== API_CATCH_ALL_SRC) {
      failures.push(`vercel.json API route must be the catch-all ${API_CATCH_ALL_SRC}, found ${catchAll.src}`);
    }
    if (catchAll.dest !== RUST_DEST) {
      failures.push(`vercel.json catch-all must target ${RUST_DEST}, found ${catchAll.dest ?? 'none'}`);
    }
    if (Array.isArray(catchAll.methods) && catchAll.methods.length) {
      failures.push('vercel.json catch-all must not restrict methods; Axum owns method handling (404/405/auth)');
    }
  }
  const catchAllIndex = routes.findIndex(route => route?.src === API_CATCH_ALL_SRC);
  const filesystemIndex = routes.findIndex(route => route?.handle === 'filesystem');
  const spaIndex = routes.findIndex(route => route?.src === '/(.*)');
  if (catchAllIndex === -1) {
    failures.push('vercel.json catch-all route is missing');
  } else {
    if (filesystemIndex !== -1 && catchAllIndex > filesystemIndex) {
      failures.push('vercel.json catch-all must precede the filesystem handle so no API path falls through to static files');
    }
    if (spaIndex !== -1 && catchAllIndex > spaIndex) {
      failures.push('vercel.json catch-all must precede the SPA fallback so unknown API paths reach Rust JSON 404, not index.html');
    }
  }
  if (!routes.some(route => route?.status === 404 && isString(route.src) && route.src.includes('openapi'))) {
    failures.push('vercel.json must keep the 404 rule for openapi/docs/redoc/health shell paths');
  }
  const headerRoutes = routes.filter(route => isObject(route?.headers));
  if (!headerRoutes.some(route => String(route.headers['Content-Security-Policy'] ?? '').includes("default-src 'self'"))) {
    failures.push('vercel.json static routes must keep the Content-Security-Policy header');
  }
  if (!headerRoutes.some(route => route.headers['X-Robots-Tag'] === 'noindex, nofollow')) {
    failures.push('vercel.json SPA fallback must keep X-Robots-Tag noindex, nofollow');
  }
  if (!headerRoutes.some(route => String(route.headers['Cache-Control'] ?? '').includes('immutable'))) {
    failures.push('vercel.json assets route must keep immutable Cache-Control');
  }

  // The SPA prerender-shell enumeration is derived from the frontend route
  // declarations; vercel.json is static, so drift can only be caught here.
  // The failure prints the exact expected `src` so the fix is a copy-paste.
  const prerenderRoutes = routes.filter(route => route?.dest === SPA_PRERENDER_DEST);
  if (prerenderRoutes.length !== 1) {
    failures.push(
      `vercel.json must contain exactly one SPA prerender route (dest ${SPA_PRERENDER_DEST}), found ${prerenderRoutes.length}; ` +
      `its src must be "${EXPECTED_SPA_PRERENDER_SRC}" (derived from frontend/src/routes/routeDeclarations.ts)`,
    );
  } else if (prerenderRoutes[0].src !== EXPECTED_SPA_PRERENDER_SRC) {
    failures.push(
      `vercel.json SPA prerender route src drifted from the frontend route declarations: ` +
      `expected "${EXPECTED_SPA_PRERENDER_SRC}", found "${prerenderRoutes[0].src}"`,
    );
  }

  // Equivalence: every catalogued operation must resolve through the one
  // catch-all. Unknown API paths also match it (Rust answers JSON 404),
  // while non-API paths must not, or static deep links would break.
  if (catchAll && catchAll.src === API_CATCH_ALL_SRC) {
    for (const operation of operations) {
      const concrete = concretePath(operation.path);
      if (!concrete.startsWith('/api')) continue;
      let matched = false;
      try {
        matched = catchAllMatches(API_CATCH_ALL_SRC, concrete);
      } catch {
        matched = false;
      }
      if (!matched) {
        failures.push(`operation ${operation.method} ${operation.path} does not resolve to the API catch-all`);
      }
    }
    for (const nonApi of ['/', '/login', '/roll', '/assets/index.js', '/health', '/openapi.json']) {
      if (catchAllMatches(API_CATCH_ALL_SRC, nonApi)) {
        failures.push(`non-API path ${nonApi} unexpectedly matches the API catch-all`);
      }
    }
    if (!catchAllMatches(API_CATCH_ALL_SRC, '/api/v2/_unknown-route-probe')) {
      failures.push('unknown API paths must reach the catch-all so Rust returns JSON 404');
    }
  }
  return failures.sort();
}

export function checkRepository(root) {
  const config = JSON.parse(readFileSync(path.join(root, 'vercel.json'), 'utf8'));
  const inventory = deriveInventory(root);
  const operations = [
    ...inventory.operations,
    ...inventory.v1_operations,
    ...inventory.unversioned_operations,
  ];
  return {config, operations, failures: checkVercelConfig(config, operations)};
}

export function main(argv = process.argv.slice(2)) {
  let root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
  const flag = argv.indexOf('--root');
  if (flag !== -1 && argv[flag + 1]) root = path.resolve(argv[flag + 1]);
  const {operations, failures} = checkRepository(root);
  if (failures.length) {
    console.error('static Vercel routing check failed:');
    for (const failure of failures) console.error(`  - ${failure}`);
    return 1;
  }
  console.log(
    `Verified static Vercel routing: one API catch-all to ${RUST_DEST}, `
    + `${operations.length} catalogued operations resolve to it.`,
  );
  return 0;
}

if (process.argv[1] && path.resolve(process.argv[1]) === path.resolve(fileURLToPath(import.meta.url))) {
  process.exit(main());
}
