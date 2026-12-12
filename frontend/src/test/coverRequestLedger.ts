/**
 * Deterministic cover-request ledger shared by the #6725 integrated browser
 * guards.
 *
 * Provider artwork is served from intercepted routes with real intrinsic
 * dimensions and explicit cache headers, so a spec observes the exact URL the
 * DOM selected, the variant it belongs to, and whether the browser reissued a
 * request after a warm-navigation remount. No external CDN is involved.
 */
import type { Page } from '@playwright/test'

export const COVER_ORIGIN = 'https://comicvine.gamespot.com'

const COVER_VARIANTS = ['scale_small', 'scale_medium', 'original'] as const
export type CoverVariant = (typeof COVER_VARIANTS)[number]

/** Narrow a URL path segment to a known cover variant without a cast. */
function coverVariant(segment: string | undefined): CoverVariant | null {
  return COVER_VARIANTS.find((variant) => variant === segment) ?? null
}

export interface CoverRequest {
  /** Exact requested URL. */
  url: string
  /** Owned issue id parsed from the provider filename, when present. */
  issueId: number | null
  /** Provider variant segment, when present. */
  variant: CoverVariant | null
  /** Monotonic request position across this page. */
  sequence: number
}

export interface CoverLedger {
  requests: CoverRequest[]
  urls: () => string[]
  requestsFor: (issueId: number) => CoverRequest[]
  variantsFor: (issueId: number) => CoverVariant[]
  countFor: (url: string) => number
}

export interface CoverRouteOptions {
  /** Hold a response before fulfilling it; return null to answer at once. */
  hold?: (request: CoverRequest) => Promise<void> | null
  /** Answer this request with a retryable server error instead of artwork. */
  fail?: (request: CoverRequest) => boolean
  /** Cache policy sent with successful artwork (default: one hour). */
  cacheControl?: string
}

/** Exact provider URL for one owned issue and display variant. */
export function coverUrl(issueId: number, variant: CoverVariant): string {
  return `${COVER_ORIGIN}/a/uploads/${variant}/1/2/${issueId}-cover.jpg`
}

function coverSvg(issueId: number | null, variant: CoverVariant | null): string {
  const [width, height] =
    variant === 'original' ? [1200, 1800] : variant === 'scale_medium' ? [400, 600] : [80, 120]
  const fill = issueId == null ? '#333333' : `hsl(${(issueId * 47) % 360} 55% 38%)`
  return `<svg xmlns="http://www.w3.org/2000/svg" width="${width}" height="${height}" viewBox="0 0 ${width} ${height}"><rect width="${width}" height="${height}" fill="${fill}"/><text x="${width / 2}" y="${height / 2}" text-anchor="middle" font-family="sans-serif" font-size="${Math.round(width / 8)}" fill="#ffffff">${issueId ?? '?'} ${variant ?? ''}</text></svg>`
}

/**
 * Install the provider cover route and return the recorded ledger.
 *
 * @param page - Browser page whose provider image requests are observed.
 * @param options - Optional hold/failure/cache behavior per request.
 * @returns The live request ledger.
 */
export async function installCoverRoutes(
  page: Page,
  options: CoverRouteOptions = {},
): Promise<CoverLedger> {
  const requests: CoverRequest[] = []
  await page.route(`${COVER_ORIGIN}/a/uploads/**`, async (route) => {
    const url = route.request().url()
    const issueMatch = /\/(\d+)-cover\.jpg/.exec(url)
    const variantMatch = /\/a\/uploads\/(scale_small|scale_medium|original)\//.exec(url)
    const request: CoverRequest = {
      url,
      issueId: issueMatch ? Number(issueMatch[1]) : null,
      variant: coverVariant(variantMatch?.[1]),
      sequence: requests.length + 1,
    }
    requests.push(request)
    const hold = options.hold?.(request)
    if (hold) await hold
    if (options.fail?.(request)) {
      await route.fulfill({ status: 503, contentType: 'text/plain', body: 'cover unavailable' })
      return
    }
    await route.fulfill({
      status: 200,
      contentType: 'image/svg+xml',
      headers: options.cacheControl
        ? { 'cache-control': options.cacheControl }
        : { 'cache-control': 'public, max-age=3600' },
      body: coverSvg(request.issueId, request.variant),
    })
  })
  return {
    requests,
    urls: () => requests.map((request) => request.url),
    requestsFor: (issueId) => requests.filter((request) => request.issueId === issueId),
    variantsFor: (issueId) => requests.flatMap((request) =>
      request.issueId === issueId && request.variant != null ? [request.variant] : []),
    countFor: (url) => requests.filter((request) => request.url === url).length,
  }
}
