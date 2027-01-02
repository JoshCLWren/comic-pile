/**
 * #4350 / #6498: the Roll browser flow never reaches the retired operations.
 *
 * Roll, the read/rate commit, the next Roll and cancel/reload run entirely on
 * the scoped Roll resources (die-state, eligible issue ids, bounded issue
 * cards) plus the browser-owned pending selection. This spec records every
 * browser request and asserts that neither `GET /api/v2/roll/bootstrap` nor
 * `POST /api/v2/readingSessions` is ever sent, including after a reload.
 */
import { expect, type Page } from '@playwright/test'
import { test } from './fixtures'

const DICE = [2, 4, 6, 8, 10, 12, 20] as const

interface RetiredRequest {
  method: string
  path: string
}

interface RollFixtureServer {
  /** Number of committed offers the fixture answered. */
  offers: () => number
}

async function installFixtures(
  page: Page,
  retired: RetiredRequest[],
): Promise<RollFixtureServer> {
  page.on('request', (request) => {
    const path = new URL(request.url()).pathname
    if (
      path === '/api/v2/roll/bootstrap' ||
      (request.method() === 'POST' && path === '/api/v2/readingSessions')
    ) {
      retired.push({ method: request.method(), path })
    }
  })
  await page.addInitScript(() => localStorage.setItem('auth_token', 'test-access-token'))

  const die = 6
  let offers = 0
  await page.context().route('**/api/**', async (route) => {
    const url = new URL(route.request().url())
    const path = url.pathname
    if (path.endsWith('/v2/auth/me')) {
      return route.fulfill({ json: { id: 1, username: 'reader', email: 'reader@example.test', preferences: {} } })
    }
    if (path.endsWith('/v2/auth/refresh')) return route.fulfill({ json: { access_token: 'test-access-token' } })
    if (path.endsWith('/v2/auth/csrf')) return route.fulfill({ json: { csrf_token: 'test-csrf' } })
    if (path.endsWith('/roll/die-state')) {
      return route.fulfill({ json: { die, default_die: 6, ladder: [...DICE], last_roll: null } })
    }
    if (path.endsWith('/roll/eligible-issue-ids')) {
      return route.fulfill({ json: {
        die,
        thread_ids: Array.from({ length: die }, (_, index) => index + 1),
        issue_ids: Array.from({ length: die }, (_, index) => (index + 1) * 10),
        pool_reason: 'ready',
      } })
    }
    if (path.endsWith('/issues/cards')) {
      // SAFETY: this fixture route only receives the bounded Roll card batch body.
      const body = route.request().postDataJSON() as { issue_ids?: number[] }
      return route.fulfill({ json: { items: (body.issue_ids ?? []).map((issueId) => ({
        issue_id: issueId,
        thread_id: issueId / 10,
        thread_title: `Roll Flow Comic ${issueId / 10}`,
        issue_number: '1',
        status: 'unread',
        mapping_state: 'unmapped',
        has_confirmed_identity: false,
        cover_image_url: null,
      })) } })
    }
    if (path.endsWith('/roll/offer')) {
      offers += 1
      const winner = offers
      return route.fulfill({ json: {
        thread_id: winner,
        result: winner,
        title: `Roll Flow Comic ${winner}`,
        format: 'issue',
        issues_remaining: 2,
        queue_position: winner,
        die_size: die,
        offset: 0,
        snoozed_count: 0,
        issue_id: winner * 10,
        issue_number: '1',
        next_issue_id: null,
        next_issue_number: null,
        total_issues: 2,
        reading_progress: null,
      } })
    }
    if (path.match(/\/v2\/issues\/\d+$/) && route.request().method() === 'PATCH') {
      // SAFETY: the fixture only receives the issue id it just offered.
      const issueId = Number(path.split('/').pop())
      return route.fulfill({ json: {
        issue: {
          issue_id: issueId,
          thread_id: issueId / 10,
          thread_title: `Roll Flow Comic ${issueId / 10}`,
          issue_number: '1',
          status: 'read',
          mapping_state: 'unmapped',
          has_confirmed_identity: false,
          cover_image_url: null,
          rating: 3,
          read_at: '2026-12-12T00:00:00Z',
        },
        thread: {
          thread_id: issueId / 10,
          status: 'active',
          issues_remaining: 1,
          next_unread_issue_id: null,
        },
        read_event_created: true,
        rating_event_created: true,
        replayed: false,
        die_after: die,
      } })
    }
    if (path.endsWith('/reading-graph')) {
      return route.fulfill({ json: {
        status: 'ok', cycles: [], cyclic_issue_ids: [], repairs: [],
        affected_lists: [], affected_threads: [], unresolved_reference_count: 0,
      } })
    }
    // The creator showcase is an object page, not a bare list: the catch-all
    // below returned [] and crashed AmbientCoverGallery on data.fallback.
    if (path.endsWith('/v2/creators/showcase')) {
      return route.fulfill({ json: { scenes: [], fallback: { issues: [] }, seed: 0, next_page_token: null } })
    }
    if (path.includes('/tags')) return route.fulfill({ json: { tags: [], direct_tags: [], effective_tags: [] } })
    if (path.endsWith('/comicvine')) return route.fulfill({ json: null })
    if (path.endsWith('/reader-context')) return route.fulfill({ json: null })
    if (path.endsWith('/reading-orders')) return route.fulfill({ json: { reading_orders: [] } })
    if (path.includes('/connections')) return route.fulfill({ json: { connected_threads: [] } })
    return route.fulfill({ json: [] })
  })
  return { offers: () => offers }
}

test('Roll, read/rate, next Roll and cancel/reload never reach the retired operations', async ({ page }) => {
  const retired: RetiredRequest[] = []
  const server = await installFixtures(page, retired)
  await page.setViewportSize({ width: 1440, height: 900 })
  await page.goto('/', { waitUntil: 'domcontentloaded' })

  const die = page.getByTestId('main-die-3d')
  await expect(die).toBeVisible()

  // Roll: the scoped pool is already loaded; the offer opens the rating view.
  await die.click()
  const rating = page.locator('.roll-rate-stage')
  await expect(rating).toBeVisible()
  expect(server.offers()).toBe(1)
  // The offer comes first: reading controls appear after "Read it" (#7772).
  await page.getByTestId('read-offer').click()

  // Read/rate: the commit marks the exact issue read and closes the view.
  await rating.getByRole('button', { name: /Mark read & save/i }).click()
  await expect(rating).toBeHidden({ timeout: 15000 })

  // Next Roll.
  await die.click()
  await expect(rating).toBeVisible()
  expect(server.offers()).toBe(2)
  await page.getByTestId('read-offer').click()

  // Cancel is browser-local; a reload must not resurrect the cancelled offer.
  await page.getByRole('button', { name: 'Cancel roll', exact: true }).click()
  await expect(rating).toBeHidden()
  await page.reload({ waitUntil: 'domcontentloaded' })
  await expect(page.getByTestId('main-die-3d')).toBeVisible()
  await expect(page.locator('.roll-rate-stage')).toHaveCount(0)

  expect(retired).toEqual([])
})
