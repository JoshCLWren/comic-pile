import { isWindowDefined } from './runtimeChecks'

/**
 * Display sizes used by shared cover presentation (#6111). `full` is reserved
 * for artwork shown as a large backdrop or in the cover viewer; every smaller
 * surface asks the provider for a resized image instead of downloading it all.
 * `hero` is the bounded large-face variant for artwork painted at die size
 * (#7087): bigger than the featured medium, never the unbounded original.
 */
export type CoverDisplaySize = 'compact' | 'standard' | 'featured' | 'hero' | 'full'

/**
 * Whether a URL may be rendered as cover art or followed as a provider link.
 *
 * Cover and ComicVine URLs come from stored provider metadata, so a malformed
 * or hostile value (for example `file:///…`, `javascript:`, or a data URL with
 * an executable type) must never reach an image load or an anchor. Only
 * `http(s)` URLs and same-origin relative/host-relative paths render; the
 * intended `data:image/…` and `blob:` artwork used by local previews and
 * user-initiated uploads also passes. Everything else is treated as missing
 * art / an absent link by callers, so Firefox never logs a repeated local-file
 * security error for a value the app never should have emitted (#7128).
 */
export function isSafeCoverUrl(value: string | null | undefined): boolean {
  if (value == null) return false
  const url = value.trim()
  if (!url) return false
  // Reject control characters anywhere (`java\tscript:`). Embedded
  // whitespace is rejected for schemes and relative paths below, but an
  // image data payload may legitimately contain spaces (an inline SVG).
  if (/[\u0000-\u001f\u007f]/.test(url)) return false
  const schemeMatch = /^([a-z][a-z0-9+.-]*):/i.exec(url)
  if (!schemeMatch) {
    if (/\s/.test(url)) return false
    // No scheme: a supported relative or host-relative path
    // (`/covers/x.jpg`, `covers/x.jpg`, `//cdn.example.test/x.jpg`).
    return !url.startsWith('\\')
  }
  const scheme = schemeMatch[1].toLowerCase()
  if (scheme === 'http' || scheme === 'https' || scheme === 'blob') {
    return !/\s/.test(url)
  }
  if (scheme === 'data') {
    // An image data payload (for example an inline SVG) may contain spaces;
    // the scheme + `image/` type prefix plus a `;`/`,` delimiter after the
    // subtype is the safety boundary (a bare `data:image/png` with no
    // delimiter or payload is rejected). The Rust and SQL guards apply the
    // same delimiter, control-character and payload-space rules (#7128).
    return /^data:image\/[a-z0-9][a-z0-9.+-]*[;,]/i.test(url)
  }
  return false
}

/**
 * Provider links (`comicvine_url`, bug-report receipts) follow the same rule
 * as covers but without the image-only `data:` allowance: a stored
 * `file:///…` or script-bearing value is never emitted as a clickable link.
 */
export function isSafeExternalLink(value: string | null | undefined): boolean {
  if (value == null) return false
  const url = value.trim()
  if (!url) return false
  if (/[\u0000-\u0020\u007f]/.test(url)) return false
  const schemeMatch = /^([a-z][a-z0-9+.-]*):/i.exec(url)
  if (!schemeMatch) {
    // Same-origin relative links (in-app routes) are safe; a bare
    // backslash path is not a URL the app should emit.
    return !url.startsWith('\\')
  }
  const scheme = schemeMatch[1].toLowerCase()
  return scheme === 'http' || scheme === 'https'
}

const COMICVINE_HOST = 'comicvine.gamespot.com'
const RESIZABLE_SEGMENTS = new Set(['original', 'scale_large', 'scale_medium', 'scale_small'])
const SEGMENT_FOR_SIZE: Record<CoverDisplaySize, string> = {
  compact: 'scale_small',
  standard: 'scale_medium',
  featured: 'scale_medium',
  hero: 'scale_large',
  full: 'original',
}

/**
 * Resolve the smallest Comic Vine variant that fits a display size.
 *
 * Comic Vine serves the same asset under `/a/uploads/<variant>/...` segments.
 * Compact covers ask for `scale_small`, standard/featured covers for
 * `scale_medium`, hero die faces for `scale_large`, and only full-size
 * artwork keeps `original`. Avatar crops
 * (`square_avatar`, `square_small`) are deliberately left alone: they are not
 * 2:3 issue covers. Non-Comic Vine or unrecognised URLs keep their exact wire
 * value, so this never invents a transform for a source we do not control.
 *
 * @param coverUrl - Exact provider URL from the card projection.
 * @param size - Display size requested by the calling surface.
 * @returns The provider URL to render, never a proxied or rehosted asset.
 */
export function coverUrlForDisplay(
  coverUrl: string | null | undefined,
  size: CoverDisplaySize,
): string | null {
  if (!coverUrl) return null
  // Invalid local-file (and other unsafe-scheme) references never render:
  // callers fall back to their existing missing-art placeholder, so repeated
  // renders cannot re-attempt a blocked `file:` load (#7128).
  if (!isSafeCoverUrl(coverUrl)) return null
  try {
    const parsed = new URL(coverUrl)
    if (parsed.hostname.toLowerCase() !== COMICVINE_HOST) return coverUrl
    const parts = parsed.pathname.split('/')
    const uploadsAt = parts.indexOf('uploads')
    const variantAt = parts.findIndex(
      (part, index) => index > uploadsAt && RESIZABLE_SEGMENTS.has(part),
    )
    // An uploads URL without a known size segment has no safe rewrite.
    if (uploadsAt < 0 || variantAt < 0) return coverUrl
    const target = SEGMENT_FOR_SIZE[size]
    if (parts[variantAt] === target) return coverUrl
    parts[variantAt] = target
    parsed.pathname = parts.join('/')
    return parsed.toString()
  } catch {
    return coverUrl
  }
}

/** A bounded same-issue retry when the provider has no hero rendition. */
export function coverUrlForHeroFallback(coverUrl: string | null | undefined): string | null {
  const featured = coverUrlForDisplay(coverUrl, 'featured')
  return featured !== coverUrlForDisplay(coverUrl, 'hero') ? featured : null
}

interface CachedCoverImage {
  image: HTMLImageElement
  settled: Promise<void>
}

/**
 * The one session image cache for cover art (#6111).
 *
 * Every deliberate warm-up and every observed successful render asks here
 * instead of retaining its own unbounded set, so the same exact URL loads at
 * most once and stays available while the reader moves between screens.
 *
 * The cap bounds retained decoded image memory, not HTTP-cache behavior:
 * 96 variants of a typical Comic Vine cover (150x225 up to 400x600 at 4 bytes
 * per pixel) is roughly 13-92 MB worst case, and comfortably covers the
 * representative navigation working set of six list tiles (30), a Queue page
 * (~25), the Roll wall (8), Rate (2) and a few detail covers. Entries are
 * evicted least-recently-used first; failed loads are never retained. Dropping
 * the last reference lets the browser release the decoded pixels, and account
 * teardown clears the whole cache.
 */
export const COVER_IMAGE_CACHE_LIMIT = 96
const images = new Map<string, CachedCoverImage>()

/** Refresh an entry's recency without changing its element or promise. */
function touch(key: string): void {
  const cached = images.get(key)
  if (!cached) return
  images.delete(key)
  images.set(key, cached)
}

/** Evict least-recently-used entries until the bounded cache fits again. */
function evictOverflow(): void {
  while (images.size > COVER_IMAGE_CACHE_LIMIT) {
    const oldest = images.keys().next().value
    if (oldest === undefined) return
    images.delete(oldest)
  }
}

/**
 * Return the shared image element for one exact URL, creating and starting its
 * single load on first use.
 *
 * @param src - Exact display URL.
 * @param fetchPriority - Optional hint for the first load only. A later caller
 *   of the same URL shares that load and cannot change it.
 * @returns The shared element, or null outside a browser (no `Image`).
 */
export function getCoverImage(
  src: string,
  fetchPriority?: 'high' | 'low' | 'auto',
): HTMLImageElement | null {
  if (!isSafeCoverUrl(src)) return null
  if (!isWindowDefined() || typeof Image === 'undefined') return null
  const key = src
  const cached = images.get(key)
  if (cached) {
    touch(key)
    return cached.image
  }
  const image = new Image()
  // Cover consumers render plain DOM images; a CORS preload is a different
  // request and can fail even when that exact URL displays successfully.
  image.decoding = 'async'
  if (fetchPriority) image.fetchPriority = fetchPriority
  let settle!: () => void
  const settled = new Promise<void>((resolve) => {
    settle = resolve
  })
  image.onload = () => settle()
  image.onerror = () => {
    // A failed preload must not poison future attempts. A late event must
    // not evict a replacement cache entry for the same URL.
    if (images.get(key)?.image === image) images.delete(key)
    settle()
  }
  images.set(key, { image, settled })
  image.src = src
  evictOverflow()
  return image
}

/**
 * Record an exact URL whose pixels a rendered image already decoded.
 *
 * This makes a return to the same variant start warm: the next mount renders
 * visible art immediately instead of a spinner and a fresh opacity fade. The
 * URL is still exact (issue + provider variant); metadata or a different
 * variant never substitutes for other artwork. A failed render never records.
 *
 * @param src - Exact URL the DOM image resolved (`currentSrc` or `src`).
 * @param image - The rendered element that reached a successful load.
 */
export function rememberLoadedCoverImage(src: string, image: HTMLImageElement): void {
  if (!src || !isSafeCoverUrl(src) || !isWindowDefined()) return
  const cached = images.get(src)
  if (cached) {
    // Keep any in-flight settlement promise so preload waiters still resolve;
    // the rendered element already proves this exact URL has pixels.
    images.delete(src)
    images.set(src, { image, settled: cached.settled })
    return
  }
  images.set(src, { image, settled: Promise.resolve() })
  evictOverflow()
}

/**
 * Whether this exact URL already rendered successfully in this session.
 *
 * Only decoded pixels count. A cache entry that exists but has not loaded
 * (for example an in-flight preload) is not warm.
 *
 * @param src - Exact display URL to check.
 * @returns True when the retained image is complete with intrinsic pixels.
 */
export function isCoverImageWarm(src: string): boolean {
  if (!isSafeCoverUrl(src)) return false
  const cached = images.get(src)
  if (!cached) return false
  if (!cached.image.complete || cached.image.naturalWidth <= 0) return false
  touch(src)
  return true
}

/**
 * Warm an exact display URL once per session. Provider CDN art is cross-origin
 * and need not send CORS headers, so preloading uses a plain image load; every
 * rendered image with the same URL then reads the browser image cache.
 *
 * @param src - Exact display URL to warm.
 * @returns A settled-on-load promise shared by every caller of the same URL.
 */
export function preloadCoverImage(src: string): Promise<void> {
  const image = getCoverImage(src)
  if (!image) return Promise.resolve()
  return images.get(src)?.settled ?? Promise.resolve()
}

/** Drop every retained cover, for example when the signed-in account ends. */
export function clearCoverImageCache(): void {
  images.clear()
}

/** Test-only reset so isolated cases do not inherit another case's warm URL. */
export function resetCoverImageCacheForTests(): void {
  clearCoverImageCache()
}
