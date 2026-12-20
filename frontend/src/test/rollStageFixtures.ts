/**
 * Deterministic Roll stage fixtures for the issue #6045 geometry matrix.
 *
 * Every response is a bounded in-memory fixture: no owner reading history is
 * read or written, and no production service is contacted. The helpers are
 * shared by the geometry and acceptance specs so the measured page is identical
 * in both.
 */
import { expect, type Page } from '@playwright/test'

export const DICE = [2, 4, 6, 8, 10, 12, 20] as const

export const VIEWPORTS = [
  { name: 'desktop-1440x900', width: 1440, height: 900 },
  { name: 'desktop-1024x768', width: 1024, height: 768 },
  { name: 'tablet-768x1024', width: 768, height: 1024 },
  { name: 'iphone-430x932', width: 430, height: 932 },
  { name: 'pixel-393x852', width: 393, height: 852 },
  { name: 'mobile-390x844', width: 390, height: 844 },
  { name: 'iphone-se-375x667', width: 375, height: 667 },
  { name: 'narrow-320x568', width: 320, height: 568 },
] as const

export interface RollStageFixtureOptions {
  /** Number of threads the pool can map to faces. */
  rollableCount?: number
  /** Number of eligible faces returned by the scoped eligibility read. */
  eligibleCount?: number
  /** Authoritative empty-pool reason when the pool has no faces. */
  poolReason?: string
  /** Long title used to prove the lower-third caption never overflows. */
  longTitle?: boolean
  /** Optional cover URL override for missing/partial cover states. */
  coverUrl?: string | null
  /** Creator showcase payload for the idle Roll wall (#6515). */
  showcase?: unknown
  /** Ambient cover pool payload for the connected wall canvas (#6870). */
  ambientPool?: unknown
}

const COVER_DATA_URI =
  'data:image/svg+xml;charset=utf-8,' +
  encodeURIComponent(
    '<svg xmlns="http://www.w3.org/2000/svg" width="400" height="600"><rect width="400" height="600" fill="#3a6ea5"/><text x="200" y="300" text-anchor="middle" font-family="sans-serif" font-size="64" fill="#fff">COMIC</text></svg>',
  )

/** Fixture cover used only by the explicit "cover present" case. */
export const FIXTURE_COVER_URL = COVER_DATA_URI

function threadTitle(id: number, longTitle: boolean): string {
  if (!longTitle) return `Stage Comic ${id}`
  return `The Unreasonably Long Comic Series Title Number ${id} That Must Never Clip Its Issue Number`
}

export async function installFixtures(
  page: Page,
  selectedDie: { value: number },
  options: RollStageFixtureOptions = {},
): Promise<void> {
  const rollableCount = options.rollableCount ?? 20
  const poolReason = options.poolReason ?? 'ready'
  const longTitle = options.longTitle ?? false
  // Eligibility is resolved per request: selecting a larger die refetches this
  // read, and the matrix must see the new face count.
  const eligibleCount = () => options.eligibleCount ?? Math.min(selectedDie.value, rollableCount)
  await page.addInitScript(() => {
    localStorage.setItem('auth_token', 'test-access-token')
    // Production sets the CSRF cookie at sign-in. Seed it before any write so
    // the app never issues a CSRF read ahead of the request under test.
    document.cookie = 'csrf_token=test-csrf; path=/'
  })
  await page.context().route('**/api/**', async (route) => {
    const url = new URL(route.request().url())
    const path = url.pathname
    if (path.endsWith('/v2/auth/me')) {
      return route.fulfill({ json: { id: 1, username: 'reader', email: 'reader@example.test', preferences: {} } })
    }
    if (path.endsWith('/v2/auth/refresh')) return route.fulfill({ json: { access_token: 'test-access-token' } })
    if (path.endsWith('/v2/auth/csrf')) {
      // Same attributes as the app's sign-in cookie (Path, Max-Age, SameSite=Lax;
      // HttpOnly is false for the double-submit token and Secure is HTTPS-only).
      return route.fulfill({
        json: { csrf_token: 'test-csrf' },
        headers: { 'Set-Cookie': 'csrf_token=test-csrf; Path=/; Max-Age=86400; SameSite=Lax' },
      })
    }
    if (path.endsWith('/roll/die-state')) {
      return route.fulfill({ json: {
        die: selectedDie.value,
        default_die: 6,
        ladder: [...DICE],
        last_roll: null,
      } })
    }
    if (path.endsWith('/roll/eligible-issue-ids')) {
      const count = eligibleCount()
      return route.fulfill({ json: {
        die: selectedDie.value,
        thread_ids: Array.from({ length: count }, (_, index) => index + 1),
        issue_ids: Array.from({ length: count }, (_, index) => (index + 1) * 10),
        pool_reason: count === 0 ? poolReason : 'ready',
      } })
    }
    if (path.endsWith('/issues/cards')) {
      // SAFETY: this fixture route only receives the Roll card batch body,
      // which is a plain object with an `issue_ids` array by contract.
      const body = route.request().postDataJSON() as { issue_ids: number[] }
      return route.fulfill({ json: { items: (body.issue_ids ?? []).map((issueId) => ({
        issue_id: issueId,
        thread_id: issueId / 10,
        thread_title: threadTitle(issueId / 10, longTitle),
        issue_number: '1',
        status: 'unread',
        mapping_state: 'unmapped',
        has_confirmed_identity: false,
        cover_image_url: options.coverUrl ?? null,
      })) } })
    }
    if (path.endsWith('/roll/offer')) {
      // Deterministic winner so the real activation path reaches Rate without
      // reading or writing owner data.
      return route.fulfill({ json: {
        thread_id: 1,
        result: 1,
        title: threadTitle(1, longTitle),
        format: 'issue',
        issues_remaining: 2,
        queue_position: 1,
        die_size: selectedDie.value,
        offset: 0,
        snoozed_count: 0,
        issue_id: 10,
        issue_number: '1',
        next_issue_id: null,
        next_issue_number: null,
        total_issues: 2,
        reading_progress: null,
      } })
    }
    if (path.endsWith('/reading-graph')) {
      return route.fulfill({ json: {
        status: 'ok', cycles: [], cyclic_issue_ids: [], repairs: [],
        affected_lists: [], affected_threads: [], unresolved_reference_count: 0,
      } })
    }
    if (path.endsWith('/v2/threads:batchGet')) {
      // The Roll snooze shelf resolves titles for browser-snoozed ids with one
      // exact-ID batch read (#6684); answer every requested id deterministically.
      const body = route.request().postDataJSON() as { thread_ids?: number[] }
      return route.fulfill({ json: { threads: (body.thread_ids ?? []).map((id) => ({
        id,
        title: threadTitle(id, longTitle),
        series_cover_image_url: null,
      })) } })
    }
    if (path.endsWith('/v2/threads')) {
      return route.fulfill({ json: { threads: [], active_count: 0, next_page_token: null, filtered_count: 0 } })
    }
    if (path.endsWith('/v2/creators/showcase')) {
      return route.fulfill({ json: options.showcase ?? { scenes: [], fallback: { issues: [] } } })
    }
    if (path.endsWith('/ambientCovers')) {
      return route.fulfill({ json: options.ambientPool ?? { items: [], next_page_token: null } })
    }
    if (path.includes('/tags')) return route.fulfill({ json: { tags: [], direct_tags: [], effective_tags: [] } })
    if (path.endsWith('/comicvine')) return route.fulfill({ json: null })
    if (path.endsWith('/reader-context')) return route.fulfill({ json: null })
    if (path.endsWith('/reading-orders')) return route.fulfill({ json: { reading_orders: [] } })
    if (path.includes('/connections')) return route.fulfill({ json: { connected_threads: [] } })
    return route.fulfill({ json: [] })
  })
}

export async function selectDie(
  page: Page,
  die: number,
  selectedDie: { value: number },
): Promise<void> {
  // #6937: one compact current-size trigger at every width; sizes are
  // menuitemradio choices, never the Reset Dice dialog.
  await page.getByTestId('roll-die-size-trigger').click()
  await page.getByRole('menuitemradio', { name: `d${die}`, exact: true }).click()
  selectedDie.value = die
  await expect(page.getByTestId('roll-candidates-trigger')).toContainText(`Candidates (${die})`)
}

export async function openRollPage(
  page: Page,
  viewport: { width: number; height: number },
  selectedDie: { value: number } = { value: 6 },
  options: RollStageFixtureOptions = {},
): Promise<void> {
  await installFixtures(page, selectedDie, options)
  await page.setViewportSize(viewport)
  await page.goto('/', { waitUntil: 'domcontentloaded' })
  await expect(page.getByTestId('roll-stage')).toBeVisible()
}
