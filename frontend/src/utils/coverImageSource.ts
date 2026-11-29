import { defaultHttpClient } from '../services/httpClient'
import { isWindowDefined } from './runtimeChecks'

/**
 * Display sizes used by shared cover presentation (#6111). `full` is reserved
 * for artwork shown as a large backdrop or in the cover viewer; every smaller
 * surface asks the provider for a resized image instead of downloading it all.
 */
export type CoverDisplaySize = 'compact' | 'standard' | 'featured' | 'full'

const COMICVINE_HOST = 'comicvine.gamespot.com'
const RESIZABLE_SEGMENTS = new Set(['original', 'scale_large', 'scale_medium', 'scale_small'])
const SEGMENT_FOR_SIZE: Record<CoverDisplaySize, string> = {
  compact: 'scale_small',
  standard: 'scale_medium',
  featured: 'scale_medium',
  full: 'original',
}

/**
 * Resolve the smallest Comic Vine variant that fits a display size.
 *
 * Comic Vine serves the same asset under `/a/uploads/<variant>/...` segments.
 * Compact covers ask for `scale_small`, standard/featured covers for
 * `scale_medium`, and only full-size artwork keeps `original`. Avatar crops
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

interface CachedCoverImage {
  image: HTMLImageElement
  settled: Promise<void>
}

/**
 * The one session image cache for cover art (#6111). Every rendered image,
 * preload and die texture asks here instead of constructing its own `Image`, so
 * the same URL loads at most once for the whole session. Comic Vine covers use
 * CORS for both display and WebGL texture upload; other providers keep their
 * normal no-CORS display path.
 */
const images = new Map<string, CachedCoverImage>()
const IMAGE_CACHE_LIMIT = 96

/**
 * CORS is required for WebGL texture uploads and is already supported by the
 * Comic Vine CDN. Other providers are left in their normal no-CORS mode so an
 * unrelated host without CORS headers still renders as an ordinary image.
 */
function usesCors(src: string, forCanvas: boolean): boolean {
  if (forCanvas) return true
  try {
    return new URL(src).hostname.toLowerCase() === COMICVINE_HOST
  } catch {
    return false
  }
}

function cacheKey(src: string, forCanvas: boolean): string {
  // Canvas textures load through the authenticated proxy into a blob URL, so
  // they must never share an element with a direct-CDN display image (#6104).
  if (forCanvas) return `canvas:${src}`
  return `${usesCors(src, forCanvas) ? 'cors:' : ''}${src}`
}

/**
 * Load a die-texture cover through the authenticated image proxy (#6104).
 *
 * The proxy needs the bearer token, which a plain HTML image element cannot
 * send, so the bytes go through the shared API client (auth and refresh) and
 * the image gets a same-origin blob URL. The texture is never tainted, so no
 * `crossOrigin` and no direct provider `src` is used. A failed fetch dispatches
 * `error`.
 */
function loadProxiedCover(image: HTMLImageElement, key: string, src: string): void {
  defaultHttpClient()
    .get<Blob>('/v2/images/proxy', { params: { url: src }, responseType: 'blob' })
    .then((blob) => {
      const objectUrl = URL.createObjectURL(blob)
      const release = () => URL.revokeObjectURL(objectUrl)
      image.addEventListener('load', release, { once: true })
      image.addEventListener('error', release, { once: true })
      image.src = objectUrl
    })
    .catch(() => {
      // Evict so a later attach retries instead of waiting on a dead image.
      if (images.get(key)?.image === image) images.delete(key)
      image.dispatchEvent(new Event('error'))
    })
}

/**
 * Return the shared image element for one exact URL, creating and starting its
 * single load on first use.
 *
 * @param src - Exact display URL.
 * @param forCanvas - Set when the decoded image will be uploaded to WebGL.
 * @returns The shared element, or null outside a browser (no `Image`).
 */
export function getCoverImage(src: string, forCanvas = false): HTMLImageElement | null {
  if (!isWindowDefined() || typeof Image === 'undefined') return null
  const key = cacheKey(src, forCanvas)
  const cached = images.get(key)
  if (cached) return cached.image
  const image = new Image()
  if (forCanvas) {
    image.decoding = 'async'
  } else if (usesCors(src, forCanvas)) {
    image.crossOrigin = 'anonymous'
    image.decoding = 'async'
  }
  let settle!: () => void
  const settled = new Promise<void>((resolve) => {
    settle = resolve
  })
  image.onload = () => settle()
  image.onerror = () => settle()
  images.set(key, { image, settled })
  if (forCanvas) loadProxiedCover(image, key, src)
  else image.src = src
  if (images.size > IMAGE_CACHE_LIMIT) {
    const oldest = images.keys().next().value
    if (oldest) images.delete(oldest)
  }
  return image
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
  return images.get(cacheKey(src, false))?.settled ?? Promise.resolve()
}

/** Test-only reset so isolated cases do not inherit another case's warmed URL. */
export function resetCoverImageCacheForTests(): void {
  images.clear()
}
