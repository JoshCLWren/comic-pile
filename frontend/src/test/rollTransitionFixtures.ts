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
  /** Hold the winning medium cover response until this resolves. */
  mediumGate?: Promise<void>
  /** Fail the winning medium cover request. */
  mediumError?: boolean
  /** Make `decode()` reject for the full-size original image. */
  decodeRejectOriginal?: boolean
  /** Withhold the eligible Roll pool while the manual reader stays usable. */
  emptyEligibility?: boolean
  /** A series reachable only through the manual picker. */
  manualThread?: { id: number; title: string } | null
  /** Hold a rate write so repeated activation is observable. */
  rateDelayMs?: number
}

/** Comic Vine-shaped cover URL for one face and display variant. */
export function providerCoverUrl(face: number, variant: 'scale_small' | 'scale_medium' | 'original' = 'scale_medium'): string {
  return `https://comicvine.gamespot.com/a/uploads/${variant}/111/roll-${face}.jpg`
}

function coverSvg(face: number, variant: string): string {
  const label = variant === 'original' ? 'ORIGINAL' : variant === 'scale_medium' ? 'MEDIUM' : 'COMPACT'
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
): Promise<{ offers: Array<{ thread_id: number; result: number }>; rateWrites: string[] }> {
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

  await page.context().route('**/a/uploads/**', async (route) => {
    const url = new URL(route.request().url())
    const variant = ['original', 'scale_medium', 'scale_small'].find((part) => url.pathname.includes(`/${part}/`)) ?? 'scale_medium'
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
        graph_status: 'ok',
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
    if (path.endsWith('/roll/bootstrap')) {
      return route.fulfill({ json: {
        session_id: 1,
        user_id: 1,
        current_die: options.die,
        manual_die: null,
        pending_thread_id: null,
        last_rolled_result: null,
        session_mode: null,
        active_thread: null,
        bandwidth: null,
        pool_reason: 'ready',
        last_read: null,
        snoozed_threads: [],
        snoozed_count: 0,
        rollable: Array.from({ length: options.die }, (_, index) => index + 1)
          .filter((id) => !options.excludeWinner || id !== options.winner)
          .map((id) => ({
          thread: {
            id,
            title: `Roll Motion Comic ${id}`,
            format: 'Comic',
            issues_remaining: 2,
            queue_position: id,
            issue_id: id * 10,
            issue_number: '1',
            next_issue_id: id * 10,
            next_issue_number: '1',
            total_issues: 2,
            reading_progress: null,
            tags: [],
            route_labels: [],
            overflow_routes_count: 0,
          },
          issue: { id: id * 10, number: '1' },
          routes: [],
          overflow_routes_count: 0,
        })),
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
  return { offers, rateWrites }
}
