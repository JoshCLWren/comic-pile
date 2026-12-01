/**
 * Canonical Vercel function builds for the native-only API.
 *
 * The Python API and the retired second Rust entrypoint no longer exist, so a
 * generated `vercel.json` must always contain exactly these two builds. Both
 * route generators apply this helper, which removes the need for a
 * post-generation strip step and keeps generation order-independent.
 */

export const RUST_BUILD_SRC = 'api/native_api.rs';
export const RUST_DEST = '/api/native_api.rs';
export const STATIC_BUILD_SRC = 'package.json';

function isParsedString(value) {
  return Object.prototype.toString.call(value) === '[object String]';
}

/**
 * Return a parsed route destination unchanged for canonical-input checks.
 *
 * The temporary native-entrypoint alias was removed with the #5877 flip. Only
 * `RUST_DEST` is a native ingress now; legacy spellings are ordinary unknown
 * destinations and are rejected by the generators and invariant checks.
 * Keeping this helper at the input boundary lets every generator narrow parsed
 * values through the same function.
 *
 * Args:
 *   value: Parsed destination value from a fragment or vercel.json route.
 *
 * Returns:
 *   The original destination value.
 */
export function canonicalNativeDest(value) {
  return value;
}

/**
 * Derive the retired ingress recorded in a previous generated manifest.
 *
 * Bot-owned `vercel.json` is regenerated after merge, so an ordinary PR can
 * change the canonical build without editing that artifact. When the previous
 * manifest names a different Rust build source, its matching `/api/*.rs`
 * destination is the stale generated ingress and is migrated to `RUST_DEST`.
 * This is an input-artifact migration only: new route declarations still use
 * `RUST_DEST` exclusively and legacy destinations remain invalid elsewhere.
 *
 * Args:
 *   document: Parsed previous Vercel configuration.
 *
 * Returns:
 *   The stale generated ingress destination, or null when the manifest is
 *   already canonical or its builds are ambiguous.
 */
export function previousNativeDest(document) {
  const builds = Array.isArray(document?.builds) ? document.builds : [];
  const staleSources = builds
    .filter(build => build?.use === '@vercel/rust'
      && isParsedString(build.src)
      && build.src !== RUST_BUILD_SRC)
    .map(build => build.src);
  if (staleSources.length !== 1 || !staleSources[0].startsWith('api/')) return null;
  const dest = `/${staleSources[0]}`;
  return dest.startsWith('/api/') ? dest : null;
}

export const CANONICAL_BUILDS = [
  {src: RUST_BUILD_SRC, use: '@vercel/rust'},
  {
    src: STATIC_BUILD_SRC,
    use: '@vercel/static-build',
    config: {distDir: 'static/react'},
  },
];

/** Return a document whose builds are the canonical native/static pair. */
export function withCanonicalBuilds(document) {
  return {...document, builds: structuredClone(CANONICAL_BUILDS)};
}

/**
 * Fail closed when a generated or deployed manifest reintroduces a second
 * native function or sends an API request to a retired ingress. This makes the
 * single-entrypoint contract (#5733) an executable build invariant instead of
 * relying on a one-off generated-artifact strip step.
 *
 * Args:
 *   document: Parsed Vercel configuration.
 *
 * Returns:
 *   The same document, unchanged, when the invariant holds.
 *
 * Throws:
 *   Error when the builds or API destinations are not unified.
 */
export function assertSingleNativeIngress(document) {
  const builds = Array.isArray(document.builds) ? document.builds : [];
  const rustBuilds = builds.filter(build => build?.use === '@vercel/rust');
  const staticBuilds = builds.filter(build => build?.src === STATIC_BUILD_SRC);
  if (rustBuilds.length !== 1 || rustBuilds[0].src !== RUST_BUILD_SRC) {
    throw new Error(
      `expected exactly one ${RUST_BUILD_SRC} @vercel/rust build, found `
      + JSON.stringify(rustBuilds.map(build => build.src)),
    );
  }
  if (staticBuilds.length !== 1 || staticBuilds[0].use !== '@vercel/static-build') {
    throw new Error(`expected exactly one ${STATIC_BUILD_SRC} static build`);
  }
  for (const route of Array.isArray(document.routes) ? document.routes : []) {
    const dest = canonicalNativeDest(route?.dest);
    if (!isParsedString(dest) || !dest.startsWith('/api/')) continue;
    if (dest !== RUST_DEST) {
      throw new Error(`API route ${route.src ?? '<unknown>'} targets retired ingress ${dest}`);
    }
  }
  return document;
}
