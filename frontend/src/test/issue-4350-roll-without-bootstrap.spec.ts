/**
 * Issue #4350 acceptance: the Roll page runs the full Roll -> Read -> Rate ->
 * next Roll and cancel/reload flows on scoped resources plus the
 * browser-owned pending selection, and never calls the retired aggregate
 * Roll read or the session-initialization write. Cancel is a local-only
 * clear (no dismiss request), and a reload restores the pool idle instead
 * of reopening a cancelled offer.
 */
import { expect, test, type Page } from '@playwright/test'

const THREADS = [
  { id: 1, title: 'Saga', issueId: 10 },
  { id: 2, title: 'X-Men', issueId: 20 },
] as const

const COVER =
  'data:image/svg+xml;charset=utf-8,' +
  encodeURIComponent(
    '<svg xmlns="http://www.w3.org/2000/svg" width="400" height="600"><rect width="400" height="600" fill="#3a6ea5"/></svg>',
  )

async function installRollFixtures(page: Page): Promise<{ offers: number[] }> {
  const offers: number[] = []
  await page.addInitScript(() => localStorage.setItem('auth_token', 'test-access-token'))
  await page.context().route('**/api/**', async (route) => {
    const request = route.request()
    const path = new URL(request.url()).pathname
    if (path.endsWith('/v2/auth/me')) {
      return route.fulfill({
        json: { id: 1, username: 'reader', email: 'reader@example.test', preferences: {} },
      })
    }
    if (path.endsWith('/v2/auth/refresh')) {
      return route.fulfill({ json: { access_token: 'test-access-token' } })
    }
    if (path.endsWith('/v2/auth/csrf')) {
      return route.fulfill({ json: { csrf_token: 'test-csrf' } })
    }
    if (path.endsWith('/roll/die-state')) {
      return route.fulfill({
        json: { die: 6, default_die: 6, ladder: [2, 4, 6, 8, 10, 12, 20], last_roll: null },
      })
    }
    if (path.endsWith('/roll/eligible-issue-ids')) {
      return route.fulfill({
        json: {
          die: 6,
          thread_ids: THREADS.map((thread) => thread.id),
          issue_ids: THREADS.map((thread) => thread.issueId),
          pool_reason: 'ready',
        },
      })
    }
    if (path.endsWith('/issues/cards')) {
      // SAFETY: this fixture route only receives the bounded Roll card batch body.
      const body = request.postDataJSON() as { issue_ids: number[] }
      return route.fulfill({
        json: {
          items: (body.issue_ids ?? []).map((issueId) => {
            const thread = THREADS.find((candidate) => candidate.issueId === issueId)
            return {
              issue_id: issueId,
              thread_id: thread?.id ?? 0,
              thread_title: thread?.title ?? 'Unknown',
              issue_number: '1',
              status: 'unread',
              mapping_state: 'unmapped',
              has_confirmed_identity: false,
              cover_image_url: COVER,
            }
          }),
        },
      })
    }
    if (path.endsWith('/roll/offer')) {
      const winner = THREADS[offers.length % THREADS.length]
      offers.push(winner.id)
      return route.fulfill({
        json: {
          thread_id: winner.id,
          title: winner.title,
          issues_remaining: 2,
          queue_position: winner.id,
          die_size: 6,
          result: 1,
          offset: 0,
          snoozed_count: 0,
          issue_id: winner.issueId,
          issue_number: '1',
          next_issue_id: winner.issueId,
          next_issue_number: '1',
          total_issues: 2,
          reading_progress: null,
          snoozed_thread_id: null,
        },
      })
    }
    if (request.method() === 'PATCH' && /\/v2\/issues\/\d+$/.test(path)) {
      // SAFETY: the fixture reads only the rated issue id from the path.
      const issueId = Number(path.split('/').at(-1))
      const thread = THREADS.find((candidate) => candidate.issueId === issueId) ?? THREADS[0]
      return route.fulfill({
        json: {
          issue: {
            issue_id: issueId,
            thread_id: thread.id,
            thread_title: thread.title,
            issue_number: '1',
            status: 'read',
            rating: 4,
            read_at: '2026-01-01T00:00:00.000Z',
            has_confirmed_identity: false,
            mapping_state: 'unmapped',
            cover_image_url: COVER,
          },
          thread: {
            thread_id: thread.id,
            id: thread.id,
            title: thread.title,
            issues_remaining: 1,
            queue_position: thread.id,
            total_issues: 2,
            reading_progress: '50%',
            status: 'active',
            last_rating: 4,
            next_unread_issue_id: thread.issueId,
            next_unread_issue_number: '2',
          },
          die_after: 6,
          final_rating: 4,
          rating_event_created: true,
          read_event_created: true,
          replayed: false,
        },
      })
    }
    if (request.method() === 'GET' && path === '/api/v2/readingSessions') {
      return route.fulfill({
        json: { reading_sessions: [{ session_id: 1, name: 'readingSessions/1' }], next_page_token: null },
      })
    }
    if (path.endsWith('/undo/1/snapshots')) {
      return route.fulfill({ json: { session_id: 1, snapshots: [{ id: 4, description: 'After rating' }] } })
    }
    if (path.endsWith('/reading-graph')) {
      return route.fulfill({ json: { status: 'ok', cycles: [], repairs: [] } })
    }
    if (path.endsWith('/v2/threads')) {
      return route.fulfill({ json: { threads: [], active_count: 0, next_page_token: null, filtered_count: 0 } })
    }
    if (path.includes('/tags')) return route.fulfill({ json: { tags: [], direct_tags: [], effective_tags: [] } })
    if (path.endsWith('/comicvine')) return route.fulfill({ json: null })
    if (path.endsWith('/reader-context')) return route.fulfill({ json: null })
    if (path.endsWith('/reading-orders')) return route.fulfill({ json: { reading_orders: [] } })
    if (path.includes('/connections')) return route.fulfill({ json: { connected_threads: [] } })
    if (path.endsWith('/reading-mode')) {
      return route.fulfill({ json: { bandwidth: null, intent: null, source: 'manual', suggested: false } })
    }
    return route.fulfill({ json: [] })
  })
  return { offers }
}

test.describe('Roll without the retired bootstrap or session init (#4350)', () => {
  test('Roll -> Rate -> next Roll and cancel/reload issue no retired requests', async ({ page }) => {
    const retiredRequests: string[] = []
    const retiredBootstrap = `/${'v2/roll/boot'}strap`
    const retiredSessionInit = `/${'v2/reading'}Sessions`
    page.on('request', (request) => {
      const url = new URL(request.url())
      if (url.pathname === retiredBootstrap) retiredRequests.push(`GET ${url.pathname}`)
      if (request.method() === 'POST' && url.pathname === retiredSessionInit) {
        retiredRequests.push(`POST ${url.pathname}`)
      }
      if (url.pathname.endsWith('/roll/dismiss-pending')) {
        retiredRequests.push(`POST ${url.pathname}`)
      }
    })

    const { offers } = await installRollFixtures(page)
    await page.goto('/', { waitUntil: 'domcontentloaded' })
    await expect(page.getByTestId('roll-candidates-trigger')).toBeVisible({ timeout: 20_000 })

    // First roll: the offer seeds the browser-owned pending selection and
    // the rating view opens on the exact offered issue.
    await page.locator('#main-die-3d').click()
    await expect(page.getByTestId('save-and-continue')).toBeVisible({ timeout: 20_000 })
    expect(offers).toEqual([1])
    const seeded = await page.evaluate(() =>
      localStorage.getItem('comicpile:roll-pending-selection:1'),
    )
    expect(seeded).toContain('"threadId":1')

    // Rate the offered issue: the selection clears on confirmed success and
    // the page returns to the pool for the next roll.
    await page.getByTestId('save-and-continue').click()
    await expect(page.getByTestId('save-and-continue')).toBeHidden({ timeout: 20_000 })
    await expect(page.locator('#main-die-3d')).toBeVisible()
    const afterRate = await page.evaluate(() =>
      localStorage.getItem('comicpile:roll-pending-selection:1'),
    )
    expect(afterRate).toBeNull()

    // Second roll, then cancel: local clear only, no server round trip.
    await page.locator('#main-die-3d').click()
    await expect(page.getByTestId('save-and-continue')).toBeVisible({ timeout: 20_000 })
    expect(offers).toEqual([1, 2])
    await page.getByRole('button', { name: 'Cancel roll' }).click()
    await expect(page.getByTestId('save-and-continue')).toBeHidden({ timeout: 20_000 })
    const afterCancel = await page.evaluate(() =>
      localStorage.getItem('comicpile:roll-pending-selection:1'),
    )
    expect(afterCancel).toBeNull()

    // Reload: the cancelled offer does not reopen; the pool is idle.
    await page.reload({ waitUntil: 'domcontentloaded' })
    await expect(page.getByTestId('roll-candidates-trigger')).toBeVisible({ timeout: 20_000 })
    await expect(page.getByTestId('save-and-continue')).toHaveCount(0)

    expect(retiredRequests).toEqual([])
  })
})
