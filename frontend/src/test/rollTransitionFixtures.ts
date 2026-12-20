/**
 * Deterministic Roll API fixtures shared by the B3 motion and B4 Rate
 * transition browser specs. No owner data and no external services.
 */
import type { Page } from '@playwright/test'

export const DICE = [2, 4, 6, 8, 10, 12, 20] as const
export const VIEWPORTS = [
  { name: 'desktop-1440x900', width: 1440, height: 900 },
  { name: 'mobile-390x844', width: 390, height: 844 },
  { name: 'mobile-320x568', width: 320, height: 568 },
] as const

export interface FixtureOptions {
  die: number
  winner: number
  missingArt?: boolean
  /** Remove the winner from the authoritative pool for the reverse-fade path. */
  excludeWinner?: boolean
  /**
   * Serve Comic Vine-shaped cover URLs so compact, featured and full requests
   * are distinct (a data URI is identical at every display size).
   */
  providerCovers?: boolean
  /** Hold the full-size original cover response for this many milliseconds. */
  originalDelayMs?: number
  /** Hold the full-size original cover response until this resolves. */
  originalGate?: Promise<void>
  /** Fail the full-size original cover request. */
  originalError?: boolean
  /** Hold the winning medium (featured) cover response until this resolves. */
  mediumGate?: Promise<void>
  /** Fail the winning medium (featured) cover request. */
  mediumError?: boolean
  /** Hold the winning hero (`scale_large`) cover response until this resolves. */
  heroGate?: Promise<void>
  /** Fail the winning hero (`scale_large`) cover request. */
  heroError?: boolean
  /** Make `decode()` reject for the full-size original image. */
  decodeRejectOriginal?: boolean
  /** Withhold the eligible Roll pool while the manual reader stays usable. */
  emptyEligibility?: boolean
  /** A series reachable only through the manual picker. */
  manualThread?: { id: number; title: string } | null
  /** Hold a rate write so repeated activation is observable. */
  rateDelayMs?: number
  /**
   * Hold the named request paths (for example the post-roll die-state and
   * eligible-issue-ids reads) until the returned promise resolves. Only
   * requests after the first `/roll/offer` are held, so the initial pool
   * read still settles the idle stage.
   */
  hold?: { paths: string[]; promise: Promise<void> }
}

/** Comic Vine-shaped cover URL for one face and display variant. */
export function providerCoverUrl(
  face: number,
  variant: 'scale_small' | 'scale_medium' | 'scale_large' | 'original' = 'scale_medium',
): string {
  return `https://comicvine.gamespot.com/a/uploads/${variant}/111/roll-${face}.jpg`
}

function coverSvg(face: number, variant: string): string {
  let label = 'COMPACT'
  if (variant === 'original') label = 'ORIGINAL'
  else if (variant === 'scale_large') label = 'HERO'
  else if (variant === 'scale_medium') label = 'MEDIUM'
  return `<svg xmlns="http://www.w3.org/2000/svg" width="400" height="600" viewBox="0 0 400 600">
    <rect width="400" height="600" fill="hsl(${face * 47} 62% 38%)"/>
    <text x="200" y="280" text-anchor="middle" font-family="sans-serif" font-size="64" fill="#fff">FACE ${face}</text>
    <text x="200" y="350" text-anchor="middle" font-family="sans-serif" font-size="40" fill="#fff">${label}</text>
  </svg>`
}

export function coverDataUri(face: number): string {
  return `data:image/svg+xml;charset=utf-8,${encodeURIComponent(coverSvg(face, 'MEDIUM'))}`
}

function issuePayload(id: number, threadId: number, issueNumber = '1') {
  return {
    id,
    thread_id: threadId,
    issue_number: issueNumber,
    status: 'unread',
    rating: null,
    read_at: null,
    created_at: '2026-01-01T00:00:00Z',
  }
}

export async function installFixtures(
  page: Page,
  options: FixtureOptions,
): Promise<{ offers: Array<{ thread_id: number; result: number }>; rateWrites: string[]; heldRefreshes: string[] }> {
  await page.addInitScript(() => localStorage.setItem('auth_token', 'test-access-token'))
  if (options.decodeRejectOriginal) {
    await page.addInitScript(() => {
      const decode = HTMLImageElement.prototype.decode
      HTMLImageElement.prototype.decode = function (this: HTMLImageElement) {
        if (this.src.includes('/original/')) return Promise.reject(new Error('decode rejected'))
        return decode ? decode.call(this) : Promise.resolve()
      }
    })
  }
  const offers: Array<{ thread_id: number; result: number }> = []
  const rateWrites: string[] = []
  let offerSeen = false
  const heldRefreshes: string[] = []

  await page.context().route('**/a/uploads/**', async (route) => {
    const url = new URL(route.request().url())
    // Each provider size is its own variant. Die faces and the Rate warm layer
    // request the hero size (#7163), with the medium size as their fallback.
    const variant = ['original', 'scale_large', 'scale_medium', 'scale_small']
      .find((part) => url.pathname.includes(`/${part}/`)) ?? 'scale_medium'
    const face = Number(/roll-(\d+)\.jpg/.exec(url.pathname)?.[1] ?? 1)
    if (variant === 'original') {
      if (options.originalGate) {
        await options.originalGate
      } else if (options.originalDelayMs) {
        await new Promise((resolve) => setTimeout(resolve, options.originalDelayMs))
      }
      if (options.originalError) {
        return route.fulfill({ status: 500, contentType: 'text/plain', body: 'cover unavailable' })
      }
    }
    if (variant === 'scale_large' && face === options.winner) {
      if (options.heroGate) await options.heroGate
      if (options.heroError) {
        return route.fulfill({ status: 500, contentType: 'text/plain', body: 'hero unavailable' })
      }
    }
    if (variant === 'scale_medium' && face === options.winner) {
      if (options.mediumGate) await options.mediumGate
      if (options.mediumError) {
        return route.fulfill({ status: 500, contentType: 'text/plain', body: 'medium unavailable' })
      }
    }
    return route.fulfill({
      status: 200,
      contentType: 'image/svg+xml',
      headers: { 'cache-control': 'public, max-age=3600' },
      body: coverSvg(face, variant),
    })
  })

  await page.context().route('**/api/**', async (route) => {
    const url = new URL(route.request().url())
    const path = url.pathname
    const method = route.request().method()

    if (path.endsWith('/v2/auth/me')) {
      return route.fulfill({ json: { id: 1, username: 'reader', email: 'reader@example.test', preferences: {} } })
    }
    if (path.endsWith('/v2/auth/refresh')) return route.fulfill({ json: { access_token: 'test-access-token' } })
    if (path.endsWith('/v2/auth/csrf')) return route.fulfill({ json: { csrf_token: 'test-csrf' } })

    if (
      (path.endsWith('/roll/die-state') || path.endsWith('/roll/eligible-issue-ids'))
      && options.hold
      && options.hold.paths.some((suffix) => path.endsWith(suffix))
      && offerSeen
    ) {
      heldRefreshes.push(path)
      await options.hold.promise
    }
    if (path.endsWith('/roll/die-state')) {
      return route.fulfill({ json: { die: options.die, default_die: 6, ladder: [...DICE], last_roll: null } })
    }
    if (path.endsWith('/roll/eligible-issue-ids')) {
      const count = options.emptyEligibility ? 0 : options.die
      return route.fulfill({ json: {
        die: options.die,
        thread_ids: Array.from({ length: count }, (_, index) => index + 1)
          .filter((id) => !options.excludeWinner || id !== options.winner),
        issue_ids: Array.from({ length: count }, (_, index) => (index + 1) * 10)
          .filter((_, index) => !options.excludeWinner || index + 1 !== options.winner),
        pool_reason: 'ready',
      } })
    }
    if (path.endsWith('/issues/cards')) {
      // SAFETY: this route only receives the bounded Roll card batch body.
      const body = route.request().postDataJSON() as { issue_ids: number[] }
      return route.fulfill({ json: { items: (body.issue_ids ?? []).map((issueId) => ({
        issue_id: issueId,
        thread_id: issueId / 10,
        thread_title: `Roll Motion Comic ${issueId / 10}`,
        issue_number: '1',
        status: 'unread',
        mapping_state: 'unmapped',
        has_confirmed_identity: false,
        cover_image_url: options.missingArt
          ? null
          : options.providerCovers
            ? providerCoverUrl(issueId / 10)
            : coverDataUri(issueId / 10),
      })) } })
    }
    if (path.endsWith('/roll/offer')) {
      const winner = { thread_id: options.winner, result: options.winner }
      offers.push(winner)
      offerSeen = true
      return route.fulfill({ json: {
        ...winner,
        title: `Roll Motion Comic ${winner.thread_id}`,
        format: 'issue',
        issues_remaining: 2,
        queue_position: winner.thread_id,
        die_size: options.die,
        offset: 0,
        snoozed_count: 0,
        issue_id: winner.thread_id * 10,
        issue_number: '1',
        next_issue_id: null,
        next_issue_number: null,
        total_issues: 2,
        reading_progress: null,
      } })
    }

    // Manual reader: owner-scoped series and issue reads, independent of Roll
    // eligibility. The pending Roll and die are never touched by these.
    if (path.endsWith('/v2/threads') && method === 'GET') {
      const manual = options.manualThread
      return route.fulfill({ json: {
        threads: manual
          ? [{
              id: manual.id,
              title: manual.title,
              format: 'Comic',
              issues_remaining: 1,
              queue_position: 1,
              next_unread_issue_number: '4',
              total_issues: 1,
              reading_progress: null,
              tags: [],
              comicvine_mapping: null,
              series_cover_image_url: null,
            }]
          : [],
        active_count: manual ? 1 : 0,
        next_page_token: null,
        filtered_count: manual ? 1 : 0,
      } })
    }
    const threadIssues = /\/v2\/threads\/(\d+)\/issues$/.exec(path)
    if (threadIssues && method === 'GET') {
      const threadId = Number(threadIssues[1])
      return route.fulfill({ json: {
        issues: [issuePayload(threadId * 10 + 4, threadId, '4')],
        next_page_token: null,
      } })
    }
    const issueById = /\/v2\/issues\/(\d+)$/.exec(path)
    if (issueById && method === 'GET') {
      const issueId = Number(issueById[1])
      return route.fulfill({ json: issuePayload(issueId, Math.floor(issueId / 10), '4') })
    }
    if (issueById && method === 'PATCH') {
      rateWrites.push(path)
      if (options.rateDelayMs) {
        await new Promise((resolve) => setTimeout(resolve, options.rateDelayMs))
      }
      const issueId = Number(issueById[1])
      const threadId = Math.floor(issueId / 10)
      return route.fulfill({ json: {
        thread: {
          thread_id: threadId,
          issues_remaining: 1,
          status: 'active',
          last_rating: 3,
          reading_progress: null,
          next_unread_issue_id: null,
        },
        issue: {
          issue_id: issueId,
          issue_number: '4',
          thread_title: `Manual Only Comic ${threadId}`,
          read_at: '2026-01-01T00:00:00Z',
        },
        die_after: options.die,
        read_event_created: true,
      } })
    }

    // The ambient cover canvas expects the CoverPoolResponse shape; the
    // catch-all below would return a bare array and crash the page.
    if (path.endsWith('/v2/ambientCovers')) {
      return route.fulfill({ json: { items: [], next_page_token: null } })
    }

    // The Roll idle stage mounts the ambient creator wall (#6701); without a
    // showcase shape its catch-all below returned an array and crashed the page.
    if (path.endsWith('/creators/showcase')) {
      return route.fulfill({ json: { scenes: [], fallback: { issues: [] } } })
    }
    if (path.endsWith('/snapshots')) return route.fulfill({ json: { snapshots: [] } })
    if (path.endsWith('/reading-graph')) {
      return route.fulfill({ json: { status: 'ok', cycles: [], cyclic_issue_ids: [], repairs: [], affected_lists: [], affected_threads: [], unresolved_reference_count: 0 } })
    }
    if (path.includes('/tags')) return route.fulfill({ json: { tags: [], direct_tags: [], effective_tags: [] } })
    if (path.endsWith('/comicvine')) return route.fulfill({ json: null })
    if (path.endsWith('/reader-context')) return route.fulfill({ json: null })
    if (path.endsWith('/reading-orders')) return route.fulfill({ json: { reading_orders: [] } })
    if (path.includes('/connections')) return route.fulfill({ json: { connected_threads: [] } })
    return route.fulfill({ json: [] })
  })
  return { offers, rateWrites, heldRefreshes }
}
