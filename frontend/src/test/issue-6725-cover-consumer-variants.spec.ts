/**
 * Issue #6725: every cover consumer requests its own provider variant.
 *
 * One exact owned issue moves across ambient showcase, History rows and Queue
 * series cards. Compact surfaces ask for scale_small, the Queue's standard
 * series frame asks for scale_medium, and no surface downloads the original,
 * another issue's asset, a rehosted proxy or an implicit provider refresh.
 */
import { expect, test, type Page } from '@playwright/test'
import { coverUrl, installCoverRoutes, type CoverLedger } from './coverRequestLedger'
import { installFixtures } from './rollTransitionFixtures'

const ISSUE_A = 101
const ISSUE_B = 102
/** Confirmed-identity batch member whose stored cover is genuinely missing. */
const ISSUE_NO_COVER = 103

function cardFor(issueId: number) {
  return {
    issue_id: issueId,
    thread_id: 500 + issueId,
    thread_title: `Variant Series ${issueId}`,
    issue_number: '1',
    status: 'unread',
    rating: null,
    mapping_state: issueId === ISSUE_NO_COVER ? 'unmapped' : 'confirmed',
    has_confirmed_identity: issueId !== ISSUE_NO_COVER,
    cover_image_url: issueId === ISSUE_NO_COVER ? null : coverUrl(issueId, 'scale_medium'),
  }
}

function showcaseScene(key: string, name: string, issueIds: number[]) {
  return {
    canonical_creator_key: key,
    display_name: name,
    average_rating: 8.2,
    ratings_count: issueIds.length,
    coverage: { status: 'complete', rated_issue_count: issueIds.length, unrated_attributed_issue_count: 0 },
    issues: issueIds.map((issueId, index) => ({
      issue_id: issueId,
      issue_number: String(index + 1),
      thread_id: 500 + issueId,
      thread_title: `Variant Series ${issueId}`,
      effective_rating: 8,
      cover_url: coverUrl(issueId, 'scale_medium'),
    })),
  }
}

const SCENES = [
  showcaseScene('creator:variant-a', 'Variant Author A', [ISSUE_A, ISSUE_B]),
  showcaseScene('creator:variant-b', 'Variant Author B', [201, 202]),
]

interface SurfaceLog {
  apiPaths: string[]
  cardBodies: number[][]
}

async function mockSurfaceApis(
  page: Page,
  options: { showcase?: boolean; activity?: boolean; threads?: boolean },
): Promise<SurfaceLog> {
  const log: SurfaceLog = { apiPaths: [], cardBodies: [] }
  await page.addInitScript(() => localStorage.setItem('auth_token', 'issue-6725-fixture-token'))
  await page.route('**/api/**', async (route) => {
    const request = route.request()
    const path = new URL(request.url()).pathname
    log.apiPaths.push(`${request.method()} ${path}`)
    const json = (body: unknown, status = 200) =>
      route.fulfill({ status, contentType: 'application/json', body: JSON.stringify(body) })

    if (path.endsWith('/auth/me')) {
      return json({ id: 1, username: 'issue-6725-qa', email: 'qa@example.invalid', is_admin: false })
    }
    if (path.endsWith('/auth/csrf')) return json({ csrf_token: 'fixture-csrf' })
    if (path.endsWith('/auth/refresh')) {
      return json({ access_token: 'issue-6725-fixture-token', refresh_token: 'fixture-refresh' })
    }
    if (request.method() === 'POST' && path.endsWith('/issues/cards')) {
      // SAFETY: this route only receives the bounded card batch body.
      const body = request.postDataJSON() as { issue_ids: number[] }
      log.cardBodies.push(body.issue_ids)
      return json({ items: body.issue_ids.map(cardFor) })
    }
    if (options.showcase && path.endsWith('/creators/showcase')) {
      return json({ scenes: SCENES, fallback: { issues: [] } })
    }
    if (options.activity && path.endsWith('/activity')) {
      const rows = [
        { event_id: 1, type: 'roll', timestamp: '2026-12-12T10:00:00Z', issue_id: ISSUE_A, thread_id: 601, thread_title: 'Variant Series 101', issue_number: '1', rating: null, die_before: 6, die_after: null, session_id: null },
        { event_id: 2, type: 'rate', timestamp: '2026-12-12T09:00:00Z', issue_id: ISSUE_A, thread_id: 601, thread_title: 'Variant Series 101', issue_number: '1', rating: 4, die_before: 6, die_after: 8, session_id: null },
        { event_id: 3, type: 'roll', timestamp: '2026-12-11T09:00:00Z', issue_id: ISSUE_B, thread_id: 602, thread_title: 'Variant Series 102', issue_number: '1', rating: null, die_before: 8, die_after: null, session_id: null },
        { event_id: 5, type: 'roll', timestamp: '2026-12-11T08:00:00Z', issue_id: ISSUE_NO_COVER, thread_id: 603, thread_title: 'Variant Series 103', issue_number: '1', rating: null, die_before: 10, die_after: null, session_id: null },
        { event_id: 4, type: 'roll', timestamp: '2026-12-10T09:00:00Z', issue_id: null, thread_id: null, thread_title: null, issue_number: null, rating: null, die_before: 4, die_after: null, session_id: null },
      ]
      return json({ activities: rows, events: rows, items: rows, next_page_token: null, next_cursor: null })
    }
    if (options.threads && path.endsWith('/v2/threads') && request.method() === 'GET') {
      const collection = new URL(request.url()).searchParams.get('collection')
      if (collection === 'completed' || collection === 'excluded') {
        return json({ threads: [], active_count: 0, next_page_token: null, filtered_count: 0 })
      }
      return json({
        threads: [
          {
            id: 1, title: 'Queue Standard Frame', format: 'Comic', issues_remaining: 2,
            status: 'active', queue_position: 1, next_unread_issue_number: '1', total_issues: 2,
            reading_progress: null, tags: [], comicvine_mapping: null,
            series_cover_image_url: coverUrl(ISSUE_A, 'scale_medium'),
          },
          {
            id: 2, title: 'Queue Missing Art', format: 'Comic', issues_remaining: 1,
            status: 'active', queue_position: 2, next_unread_issue_number: '1', total_issues: 1,
            reading_progress: null, tags: [], comicvine_mapping: null,
            series_cover_image_url: null,
          },
        ],
        active_count: 2,
        next_page_token: null,
        filtered_count: 2,
      })
    }
    if (path.endsWith('/readingSessions') && request.method() === 'GET') {
      return json({ sessions: [], next_page_token: null })
    }
    if (/\/tags\/effective\/threads\/\d+\/issues$/.test(path)) return json({ issues: [] })
    if (path.includes('/tags/effective/')) {
      return json({ target_type: 'Issue', target_id: 0, direct_tags: [], effective_tags: [] })
    }
    if (path.includes('/tags')) return json({ tags: [] })
    if (path.includes('/queue')) return json([])
    return json({})
  })
  return log
}

function expectNoOriginalOrProxy(ledger: CoverLedger, apiPaths: readonly string[]): void {
  expect(ledger.requests.filter((request) => request.variant === 'original')).toEqual([])
  expect(apiPaths.filter((path) => path.includes('/images/proxy'))).toEqual([])
  expect(apiPaths.filter((path) => path.includes('metadata:refresh'))).toEqual([])
}

test.describe('Issue #6725: cover consumer variants', () => {
  test('ambient showcase requests only the selected scene compactly at low priority', async ({ browser }) => {
    const context = await browser.newContext({ viewport: { width: 1280, height: 900 } })
    const page = await context.newPage()
    const ledger = await installCoverRoutes(page)
    const log = await mockSurfaceApis(page, { showcase: true })

    await page.goto('/more', { waitUntil: 'domcontentloaded' })
    const strip = page.getByTestId('creator-showcase-strip')
    await expect(strip).toBeVisible()
    await expect(strip.getByRole('link', { name: 'Variant Author A' })).toBeVisible()

    const attributes = await strip.locator('img').evaluateAll((images) =>
      images.map((image) => ({
        loading: image.getAttribute('loading'),
        fetchPriority: image.getAttribute('fetchpriority'),
      })),
    )
    expect(attributes.length).toBeGreaterThan(0)
    for (const attribute of attributes) {
      expect(attribute).toEqual({ loading: 'lazy', fetchPriority: 'low' })
    }

    await expect.poll(() => ledger.requests.length).toBeGreaterThan(0)
    for (const request of ledger.requests) {
      expect([ISSUE_A, ISSUE_B], `cross-issue substitution ${request.url}`).toContain(request.issueId)
      expect(request.variant).toBe('scale_small')
    }
    expect(ledger.requests.some((request) => [201, 202].includes(request.issueId ?? 0))).toBe(false)

    await strip.getByRole('button', { name: 'Next creator' }).click()
    await expect(strip.getByRole('link', { name: 'Variant Author B' })).toBeVisible()
    await expect.poll(() => ledger.requests.some((request) => [201, 202].includes(request.issueId ?? 0))).toBe(true)
    for (const request of ledger.requests) expect(request.variant).toBe('scale_small')
    expectNoOriginalOrProxy(ledger, log.apiPaths)
    await context.close()
  })

  test('History rows share one bounded compact card batch and never invent art', async ({ browser }) => {
    const context = await browser.newContext({ viewport: { width: 1280, height: 900 } })
    const page = await context.newPage()
    const ledger = await installCoverRoutes(page)
    const log = await mockSurfaceApis(page, { activity: true })

    await page.goto('/history', { waitUntil: 'domcontentloaded' })
    await expect(page.getByRole('list', { name: 'Activity history' })).toBeVisible()
    await expect(page.getByTestId('history-issue-actions')).toHaveCount(4)

    // Repeated rows and one coverless issue collapse to one sorted batch.
    await expect.poll(() => log.cardBodies.length).toBe(1)
    expect(log.cardBodies[0]).toEqual([ISSUE_A, ISSUE_B, ISSUE_NO_COVER])

    await expect.poll(() => ledger.requests.length).toBeGreaterThan(0)
    for (const request of ledger.requests) {
      expect([ISSUE_A, ISSUE_B], `cross-issue substitution ${request.url}`).toContain(request.issueId)
      expect(request.variant).toBe('scale_small')
    }
    // The missing-art row keeps its placeholder instead of borrowing a cover.
    expect(ledger.requests.some((request) => request.issueId === ISSUE_NO_COVER)).toBe(false)
    await expect(page.getByTestId('comic-issue-cover-placeholder').first()).toBeVisible()
    expectNoOriginalOrProxy(ledger, log.apiPaths)
    await context.close()
  })

  test('Queue series frames request the standard variant and missing art stays a placeholder', async ({ browser }) => {
    const context = await browser.newContext({ viewport: { width: 1280, height: 900 } })
    const page = await context.newPage()
    const ledger = await installCoverRoutes(page)
    const log = await mockSurfaceApis(page, { threads: true })

    await page.goto('/queue', { waitUntil: 'domcontentloaded' })
    await expect(page.getByTestId('queue-thread-item')).toHaveCount(2)
    await expect(page.getByTestId('queue-thread-series-cover-placeholder')).toHaveCount(1)

    await expect.poll(() => ledger.requestsFor(ISSUE_A).length).toBeGreaterThan(0)
    for (const request of ledger.requests) {
      expect(request.issueId).toBe(ISSUE_A)
      expect(request.variant).toBe('scale_medium')
    }
    // The series without confirmed art requests no substitute cover.
    expect(ledger.requests.some((request) => request.issueId === ISSUE_B)).toBe(false)
    expectNoOriginalOrProxy(ledger, log.apiPaths)
    await context.close()
  })

  test('Roll pool requests compact faces while Rate upgrades only the winner to featured then original', async ({ page }) => {
    const requested: string[] = []
    page.on('request', (request) => {
      if (request.url().includes('/a/uploads/')) requested.push(request.url())
    })
    await installFixtures(page, { die: 6, winner: 4, providerCovers: true })
    await page.setViewportSize({ width: 1440, height: 900 })
    await page.goto('/', { waitUntil: 'domcontentloaded' })
    await expect(page.getByTestId('main-die-3d')).toBeVisible()
    await page.getByTestId('main-die-3d').click()
    await expect(page.locator('.roll-rate-stage')).toBeVisible({ timeout: 15000 })

    // Candidate thumbnails are compact: no pool face downloads medium/original.
    const poolRequests = requested.filter((url) => !url.includes('roll-4'))
    expect(poolRequests.length).toBeGreaterThan(0)
    for (const url of poolRequests) expect(url).toContain('/scale_small/')

    // The winning Rate surface upgrades its exact issue from warm medium to
    // the provider original; no other issue receives the full-size request.
    await expect.poll(() => requested.some((url) => url.includes('/scale_medium/') && url.includes('roll-4'))).toBe(true)
    await expect.poll(
      () => requested.some((url) => url.includes('/original/') && url.includes('roll-4')),
      { timeout: 10000 },
    ).toBe(true)
    expect(requested.filter((url) => url.includes('/original/')).every((url) => url.includes('roll-4'))).toBe(true)
  })
})
