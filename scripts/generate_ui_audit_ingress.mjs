#!/usr/bin/env node
/** Generate the UI audit's HTTP-method-aware nginx ingress from production routing.
 *
 * Every API request is owned by native Rust after the Python API teardown.
 * Never maintain a separate hand-written API allowlist here: it drifts during
 * the cutover and turns real Rust endpoints into misleading 404s.
 */
import {readFileSync, writeFileSync} from 'node:fs';
import {pathToFileURL} from 'node:url';
import {canonicalNativeDest, previousNativeDest, RUST_DEST} from './vercel_builds.mjs';

// The whole /api surface is served by the single canonical native Rust ingress.
// The temporary entrypoint alias is gone, so every other destination is
// retired. The one exception is a bot-owned previous manifest whose Rust build
// source still names the retired entrypoint: its matching route destinations
// are migrated at the input boundary, never treated as a valid new fragment.
// The Rust service stamps `x-comicpile-api-runtime` on every response itself,
// so this ingress must NOT re-add it: a second add_header would surface to
// browsers as "rust, rust" and break the acceptance contract of the native
// runtime header check.
function auditRoutes(config) {
  const staleDest = previousNativeDest(config);
  return config.routes.map(route => {
    if (!Object.hasOwn(route, 'dest')) return route;
    const dest = canonicalNativeDest(route.dest);
    return staleDest !== null && dest === staleDest ? {...route, dest: RUST_DEST} : {...route, dest};
  });
}

const RUST = {has: dest => canonicalNativeDest(dest) === RUST_DEST};
const FALLBACK = '/api(?:/.*)?';
const ALL_METHODS = ['GET', 'POST', 'PUT', 'PATCH', 'DELETE', 'HEAD', 'OPTIONS'];

export function renderAuditIngress(config) {
  if (!Array.isArray(config?.routes)) throw new Error('vercel.json needs routes');
  const expressions = [];
  let hasRustFallback = false;
  for (const route of auditRoutes(config)) {
    if (route.src === FALLBACK) {
      if (!RUST.has(route.dest)) throw new Error('API fallback must use Rust');
      hasRustFallback = true;
      continue;
    }
    if (!route.src?.startsWith('/api/') && !route.src?.startsWith('^/api/')) continue;
    if (!RUST.has(route.dest)) {
      throw new Error(`Unknown API destination ${route.dest} for ${route.src}`);
    }
    if (/[\r\n;]/.test(route.src)) throw new Error('Unsafe nginx ingress expression');
    const methods = route.methods ?? ALL_METHODS;
    if (!Array.isArray(methods) || methods.length === 0 ||
        methods.some(method => !ALL_METHODS.includes(method))) {
      throw new Error(`Invalid HTTP methods for ${route.src}`);
    }
    const source = route.src.replace(/^\^/, '').replace(/\$$/, '');
    const expression = `~^(?:${methods.join('|')}):(?:${source})$`;
    expressions.push(`    ${expression} rust;`);
  }
  // The static catch-all alone is sufficient (#6752): the nginx default
  // below already sends every /api request to Rust, so explicit per-route
  // expressions are optional defensive detail, never a requirement.
  if (!hasRustFallback) {
    throw new Error('Audit requires the Rust catch-all default');
  }
  return `# Generated from vercel.json by scripts/generate_ui_audit_ingress.mjs.
# Production ingress order is authoritative. The default API 404 is Rust.
map "$request_method:$uri" $audit_api_runtime {
    default rust;
${expressions.join('\n')}
}

map $audit_api_runtime $audit_api_upstream {
    rust http://127.0.0.1:8010;
}

server {
    listen 8080;
    server_name _;
    client_max_body_size 16m;

    location ^~ /api/ {
        proxy_pass $audit_api_upstream;
        proxy_http_version 1.1;
        proxy_set_header Host $host;
        proxy_set_header X-Forwarded-Proto $scheme;
        add_header X-ComicPile-API-Runtime $audit_api_runtime always;
    }
    location = /api {
        proxy_pass $audit_api_upstream;
        proxy_http_version 1.1;
        proxy_set_header Host $host;
        add_header X-ComicPile-API-Runtime $audit_api_runtime always;
    }
    location = /health {
        proxy_pass http://127.0.0.1:8010/health;
        proxy_http_version 1.1;
        proxy_set_header Host $host;
    }
    location / {
        root /usr/share/nginx/html;
        try_files $uri /index.html;
    }
}
`;
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  const [, , configFile, outputFile] = process.argv;
  if (!configFile || !outputFile) {
    throw new Error('Usage: node generate_ui_audit_ingress.mjs vercel.json output.conf');
  }
  writeFileSync(outputFile, renderAuditIngress(JSON.parse(readFileSync(configFile, 'utf8'))));
  console.log(`Generated Rust-default UI audit ingress: ${outputFile}`);
}
