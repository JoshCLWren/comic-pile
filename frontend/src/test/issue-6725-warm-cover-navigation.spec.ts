/**
 * Issue #6725: warm cross-screen navigation and correction invalidation.
 *
 * A cover that already painted must remount visible without a spinner or fade,
 * and a cacheable exact URL must not transfer twice. Moving to a surface that
 * legitimately renders a different provider size may request that separate URL,
 * but it never substitutes one issue's art for another. An explicit cover
 * correction invalidates the old projection, and a failed refresh stays a
 * truthful retry instead of leaving stale artwork on screen.
 */
import { expect, test, type Page } from '@playwright/test'
import { coverUrl, installCoverRoutes, type CoverLedger } from './coverRequestLedger'

const FIRST_LIST = 1
/** Hold on a repeated compact request, far longer than the 700 ms repaint window. */
const REVISIT_HOLD_MS = 2500
const WARM_IDS = [11, 12, 13]
const OTHER_IDS = [21, 22, 23]
/** A genuinely different provider asset persisted by the explicit repair. */
const CORRECTED_COVER = 'https://comicvine.gamespot.com/a/uploads/scale_medium/9/9/911-cover.jpg'
const CORRECTED_COMPACT = 'https://comicvine.gamespot.com/a/uploads/scale_small/9/9/911-cover.jpg'

const LISTS = [
  { id: FIRST_LIST, name: 'Warm List 1', mode: 'loose', preview_issue_ids: WARM_IDS },
  { id: 2, name: 'Warm List 2', mode: 'strict', preview_issue_ids: OTHER_IDS },
] as const

function entry(issueId: number, position: number) {
  return {
    id: position,
    position,
    issue_id: issueId,
    thread_id: 500 + issueId,
    series_name: `Warm Series ${issueId}`,
    issue_number: '1',
    status: 'unread',
    gate: 'none',
    skipped: false,
    availability: 'available',
  }
}

function readerView(listId: number) {
  const list = LISTS.find((candidate) => candidate.id === listId)
  if (!list) throw new Error(`unexpected list ${listId}`)
  return {
    list_id: listId,
    name: list.name,
    mode: list.mode,
    entries: list.preview_issue_ids.map((issueId, index) => entry(issueId, index + 1)),
  }
}

function listDetail(listId: number) {
  const view = readerView(listId)
  return {
    ...view,
    id: listId,
    user_id: 1,
    description: null,
    issue_count: view.entries.length,
    created_at: '2026-12-12T00:00:00Z',
    updated_at: '2026-12-12T00:00:00Z',
    list_version: 1,
    source_revision_sha: null,
    source_content_hash: null,
    selections: null,
    overlap_decisions: null,
  }
}

interface WarmApiState {
  /** Cover the card projection returns for issue 11 after an explicit repair. */
  correctedCover: string | null
  /** Remaining metadata refresh attempts that must fail before succeeding. */
  refreshFailures: number
  refreshCalls: number
  cardBodies: number[][]
  apiPaths: string[]
}

function cardFor(issueId: number, state: WarmApiState) {
  const corrected = issueId === WARM_IDS[0] ? state.correctedCover : null
  return {
    issue_id: issueId,
    thread_id: 500 + issueId,
    thread_title: `Warm Series ${issueId}`,
    issue_number: '1',
    status: 'unread',
    rating: null,
    mapping_state: 'confirmed',
    has_confirmed_identity: true,
    cover_image_url: corrected ?? coverUrl(issueId, 'scale_medium'),
  }
}

async function mockWarmApis(page: Page): Promise<WarmApiState> {
  const state: WarmApiState = {
    correctedCover: null,
    refreshFailures: 1,
    refreshCalls: 0,
    cardBodies: [],
    apiPaths: [],
  }
  await page.addInitScript(() => localStorage.setItem('auth_token', 'issue-6725-warm-token'))
  await page.route('**/api/**', async (route) => {
    const request = route.request()
    const path = new URL(request.url()).pathname
    state.apiPaths.push(`${request.method()} ${path}`)
    const json = (body: unknown, status = 200) =>
      route.fulfill({ status, contentType: 'application/json', body: JSON.stringify(body) })

    if (path.endsWith('/auth/me')) {
      return json({ id: 1, username: 'issue-6725-warm', email: 'warm@example.invalid', is_admin: false })
    }
    if (path.endsWith('/auth/csrf')) return json({ csrf_token: 'fixture-csrf' })
    if (path.endsWith('/auth/refresh')) {
      return json({ access_token: 'issue-6725-warm-token', refresh_token: 'fixture-refresh' })
    }
    if (request.method() === 'POST' && path.endsWith('/issues/cards')) {
      // SAFETY: this route only receives the bounded card batch body.
      const body = request.postDataJSON() as { issue_ids: number[] }
      state.cardBodies.push(body.issue_ids)
      return json({ items: body.issue_ids.map((issueId) => cardFor(issueId, state)) })
    }
    const readerMatch = path.match(/\/reading-lists\/(\d+)\/reader$/)
    if (readerMatch) return json(readerView(Number(readerMatch[1])))
    const detailMatch = path.match(/\/reading-lists\/(\d+)$/)
    if (detailMatch && request.method() === 'GET') return json(listDetail(Number(detailMatch[1])))
    if (path.endsWith('/reading-lists')) {
      return json(LISTS.map((list) => ({
        id: list.id,
        name: list.name,
        description: null,
        mode: list.mode,
        issue_count: list.preview_issue_ids.length,
        active_count: list.preview_issue_ids.length,
        read_count: 0,
        preview_issue_ids: [...list.preview_issue_ids],
        updated_at: '2026-12-12T00:00:00Z',
      })))
    }
    if (path.endsWith('/v2/threads') && request.method() === 'GET') {
      const collection = new URL(request.url()).searchParams.get('collection')
      if (collection === 'completed' || collection === 'excluded') {
        return json({ threads: [], active_count: 0, next_page_token: null, filtered_count: 0 })
      }
      return json({
        threads: [{
          id: 1, title: 'Warm Queue Frame', format: 'Comic', issues_remaining: 3,
          status: 'active', queue_position: 1, next_unread_issue_number: '1', total_issues: 3,
          reading_progress: null, tags: [], comicvine_mapping: null,
          series_cover_image_url: state.correctedCover ?? coverUrl(WARM_IDS[0], 'scale_medium'),
          maintenance: {
            unmapped_issue_count: 0,
            mapped_missing_cover_count: 1,
            missing_cover_issue_count: 1,
            affected_issue_count: 1,
            affected_issue_limit_reached: false,
            affected_issues: [{
              issue_id: WARM_IDS[0],
              issue_number: '1',
              status: 'unread',
              has_confirmed_identity: true,
              cover_image_url: null,
            }],
          },
        }],
        active_count: 1,
        next_page_token: null,
        filtered_count: 1,
      })
    }
    const refreshMatch = path.match(/\/comicvine\/issues\/(\d+)\/metadata:refresh$/)
    if (refreshMatch && request.method() === 'POST') {
      state.refreshCalls += 1
      if (state.refreshFailures > 0) {
        state.refreshFailures -= 1
        return json({
          issue_id: Number(refreshMatch[1]),
          refreshed: false,
          outcome: 'provider_unavailable',
          retry_after_seconds: null,
          comicvine_issue_id: '9001',
        })
      }
      state.correctedCover = CORRECTED_COVER
      return json({
        issue_id: Number(refreshMatch[1]),
        refreshed: true,
        outcome: 'complete',
        retry_after_seconds: null,
        comicvine_issue_id: '9001',
      })
    }
    if (path.endsWith('/readingSessions') && request.method() === 'GET') {
      return json({ sessions: [], next_page_token: null })
    }
    if (path.endsWith('/globalCblDefinitions')) return json({ definitions: [], next_page_token: null })
    if (path.endsWith('/sharedDefinition')) return json({ definition: null })
    if (path.endsWith('/reading-graph')) {
      return json({
        status: 'ok', cycles: [], cyclic_issue_ids: [], repairs: [],
        affected_lists: [], affected_threads: [], unresolved_reference_count: 0,
      })
    }
    if (/\/tags\/effective\/threads\/\d+\/issues$/.test(path)) return json({ issues: [] })
    if (path.includes('/tags/effective/')) {
      return json({ target_type: 'Issue', target_id: 0, direct_tags: [], effective_tags: [] })
    }
    if (path.includes('/tags')) return json({ tags: [] })
    if (path.includes('/queue')) return json([])
    if (path.endsWith('/reader-context')) return json(null)
    if (path.endsWith('/comicvine')) return json(null)
    return json({})
  })
  return state
}

function expectNoOriginalOrProxy(ledger: CoverLedger, apiPaths: readonly string[]): void {
  expect(ledger.requests.filter((request) => request.variant === 'original')).toEqual([])
  expect(apiPaths.filter((path) => path.includes('/images/proxy'))).toEqual([])
}

test.describe('Issue #6725: warm cover navigation', () => {
  test('A→B→A repaints the warm exact variant without a second transfer while a larger surface gets its own URL', async ({ browser }) => {
    const context = await browser.newContext({ viewport: { width: 1280, height: 1000 } })
    const page = await context.newPage()
    // Any repeat request for a compact URL is held well past the repaint
    // window, so only the warm session cache can explain an immediately
    // visible strip on the revisit (the same hold #6723 uses).
    const seen = new Map<string, number>()
    const ledger = await installCoverRoutes(page, {
      hold: (request) => {
        const count = (seen.get(request.url) ?? 0) + 1
        seen.set(request.url, count)
        return count > 1 && request.variant === 'scale_small'
          ? new Promise<void>((resolve) => setTimeout(resolve, REVISIT_HOLD_MS))
          : null
      },
    })
    await mockWarmApis(page)

    await page.goto('/reading-lists', { waitUntil: 'domcontentloaded' })
    const strip = page.getByTestId('reading-list-cover-strip').first()
    await expect(strip.getByRole('img')).toHaveCount(WARM_IDS.length)
    for (const issueId of WARM_IDS) {
      await expect.poll(() => ledger.countFor(coverUrl(issueId, 'scale_small'))).toBe(1)
    }

    // B: the Queue renders the same exact issue in its standard series frame,
    // which is a legitimately different provider size and may request it.
    await page.getByRole('link', { name: 'My Comics page' }).click()
    await expect(page).toHaveURL(/\/queue$/)
    await expect(page.getByTestId('queue-thread-item')).toHaveCount(1)
    await expect.poll(() => ledger.countFor(coverUrl(WARM_IDS[0], 'scale_medium'))).toBe(1)
    // A larger frame never reuses the compact URL as if it were its own art.
    expect(ledger.requestsFor(WARM_IDS[0]).map((request) => request.variant).sort())
      .toEqual(['scale_medium', 'scale_small'])

    // A again: the compact strip remounts from the session cache.
    await page.getByRole('link', { name: 'Reading Lists page' }).click()
    await expect(page).toHaveURL(/\/reading-lists$/)
    const revisited = page.getByTestId('reading-list-cover-strip').first()
    await expect(revisited.getByRole('img')).toHaveCount(WARM_IDS.length)
    await expect(revisited.locator('[role="status"]')).toHaveCount(0, { timeout: 700 })
    for (const cover of await revisited.getByRole('img').all()) {
      await expect(cover).toHaveClass(/opacity-100/, { timeout: 700 })
      await expect(cover).not.toHaveClass(/opacity-0/)
    }
    // Warm means no redundant transferred bytes for the exact cacheable URL.
    for (const issueId of WARM_IDS) {
      expect(ledger.countFor(coverUrl(issueId, 'scale_small'))).toBe(1)
    }
    await context.close()
  })

  test('a failed cover is never retained as stale art; the next mount retries the exact issue', async ({ browser }) => {
    const context = await browser.newContext({ viewport: { width: 1280, height: 1000 } })
    const page = await context.newPage()
    const failed = new Set<string>()
    const ledger = await installCoverRoutes(page, {
      fail: (request) => {
        if (request.issueId !== WARM_IDS[1] || failed.has(request.url)) return false
        failed.add(request.url)
        return true
      },
    })
    await mockWarmApis(page)

    await page.goto('/reading-lists', { waitUntil: 'domcontentloaded' })
    const brokenCover = page.locator(`img[alt="Cover for Warm Series ${WARM_IDS[1]} #1"]`).first()
    await expect(brokenCover).toHaveClass(/hidden/)
    // A failed load is not warm: it is not painted as if it were real art.
    await expect(brokenCover).not.toHaveClass(/opacity-100/)

    // A fresh document retries the exact issue instead of retaining the
    // failure; successful neighbors still come from the HTTP cache.
    await page.reload({ waitUntil: 'domcontentloaded' })
    const retriedCover = page.locator(`img[alt="Cover for Warm Series ${WARM_IDS[1]} #1"]`).first()
    await expect(retriedCover).not.toHaveClass(/hidden/)
    await expect(retriedCover).toHaveClass(/opacity-100/)
    await expect.poll(() => ledger.countFor(coverUrl(WARM_IDS[1], 'scale_small'))).toBe(2)
    // The retry keeps the exact issue URL; no neighbor's warm art substitutes.
    expect(ledger.requestsFor(WARM_IDS[1]).every((request) => request.url === coverUrl(WARM_IDS[1], 'scale_small'))).toBe(true)
    await context.close()
  })

  test('an explicit cover correction invalidates the old projection after a truthful retry', async ({ browser }) => {
    const context = await browser.newContext({ viewport: { width: 1280, height: 1000 } })
    const page = await context.newPage()
    const ledger = await installCoverRoutes(page)
    const state = await mockWarmApis(page)

    await page.goto('/reading-lists', { waitUntil: 'domcontentloaded' })
    await expect.poll(() => ledger.countFor(coverUrl(WARM_IDS[0], 'scale_small'))).toBe(1)

    await page.getByRole('link', { name: 'My Comics page' }).click()
    await expect(page).toHaveURL(/\/queue$/)
    await page.getByRole('button', { name: /^Show details for / }).first().click()
    await page.getByTestId('queue-maintenance-toggle').click()
    const retry = page.getByTestId(`queue-maintenance-refresh-${WARM_IDS[0]}`)

    // First explicit repair is an honest provider failure, with Retry offered.
    await retry.click()
    await expect(page.getByRole('status').filter({ hasText: 'ComicVine is unavailable' })).toBeVisible()
    await expect(retry).toHaveText('Retry cover')
    expect(state.correctedCover).toBeNull()

    // Retry persists the corrected cover and invalidates the shared projection.
    await retry.click()
    await expect.poll(() => state.refreshCalls).toBe(2)
    expect(state.correctedCover).toBe(CORRECTED_COVER)

    await page.getByRole('link', { name: 'Reading Lists page' }).click()
    await expect(page).toHaveURL(/\/reading-lists$/)
    const corrected = page.getByRole('img', { name: `Cover for Warm Series ${WARM_IDS[0]} #1` }).first()
    await expect(corrected).toHaveAttribute('src', CORRECTED_COMPACT)
    // The stale pre-correction projection is gone from the DOM even though the
    // old URL may still exist in the browser's private HTTP cache.
    const renderedSources = await page.getByRole('img', { name: `Cover for Warm Series ${WARM_IDS[0]} #1` })
      .evaluateAll((images) => images.map((image) => image.getAttribute('src')))
    expect(renderedSources).toContain(CORRECTED_COMPACT)
    expect(renderedSources).not.toContain(coverUrl(WARM_IDS[0], 'scale_small'))
    expectNoOriginalOrProxy(ledger, state.apiPaths)
    await context.close()
  })
})
