/**
 * Deterministic Roll API fixtures shared by the B3 motion and B4 Rate
 * transition browser specs. No owner data and no external services.
 */
import type { Page } from '@playwright/test'

export const DICE = [2, 4, 6, 8, 10, 12, 20] as const
export const VIEWPORTS = [
  { name: 'desktop-1440x900', width: 1440, height: 900 },
  { name: 'mobile-390x844', width: 390, height: 844 },
] as const

export interface FixtureOptions {
  die: number
  winner: number
  missingArt?: boolean
  /** Remove the winner from the authoritative pool for the reverse-fade path. */
  excludeWinner?: boolean
}

export function coverDataUri(face: number): string {
  const svg = `<svg xmlns="http://www.w3.org/2000/svg" width="400" height="600" viewBox="0 0 400 600">
    <rect width="400" height="600" fill="hsl(${face * 47} 62% 38%)"/>
    <text x="200" y="300" text-anchor="middle" font-family="sans-serif" font-size="72" fill="#fff">FACE ${face}</text>
  </svg>`
  return `data:image/svg+xml;charset=utf-8,${encodeURIComponent(svg)}`
}

export async function installFixtures(
  page: Page,
  options: FixtureOptions,
): Promise<{ offers: Array<{ thread_id: number; result: number }> }> {
  await page.addInitScript(() => localStorage.setItem('auth_token', 'test-access-token'))
  const offers: Array<{ thread_id: number; result: number }> = []
  await page.context().route('**/api/**', async (route) => {
    const url = new URL(route.request().url())
    const path = url.pathname
    if (path.endsWith('/v2/auth/me')) {
      return route.fulfill({ json: { id: 1, username: 'reader', email: 'reader@example.test', preferences: {} } })
    }
    if (path.endsWith('/v2/auth/refresh')) return route.fulfill({ json: { access_token: 'test-access-token' } })
    if (path.endsWith('/v2/auth/csrf')) return route.fulfill({ json: { csrf_token: 'test-csrf' } })
    if (path.endsWith('/roll/die-state')) {
      return route.fulfill({ json: { die: options.die, default_die: 6, ladder: [...DICE], last_roll: null } })
    }
    if (path.endsWith('/roll/eligible-issue-ids')) {
      return route.fulfill({ json: {
        die: options.die,
        thread_ids: Array.from({ length: options.die }, (_, index) => index + 1)
          .filter((id) => !options.excludeWinner || id !== options.winner),
        issue_ids: Array.from({ length: options.die }, (_, index) => (index + 1) * 10)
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
        cover_image_url: options.missingArt && issueId === options.winner * 10 ? null : coverDataUri(issueId / 10),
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
  return { offers }
}
