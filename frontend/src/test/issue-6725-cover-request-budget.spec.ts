/**
 * Issue #6725: integrated cover request budgets across real screens.
 *
 * The child fixes (#6720 lazy ownership, #6721 bounded Reading Lists index,
 * #6722 per-surface provider variant, #6723 warm reuse, #6724 ambient
 * priority) each own a focused guard. This spec connects the actual consumers:
 * one exact owned issue is shown on several rendered routes, and the browser
 * ledger proves each surface requests only its own provider variant, never a
 * proxy, metadata refresh or another issue's art.
 */
import { expect, test, type Page } from '@playwright/test'
import { coverUrl, installCoverRoutes, type CoverLedger } from './coverRequestLedger'

const LISTS_PER_PAGE = 6
const PREVIEWS_PER_LIST = 5
const LIST_IDS = Array.from({ length: 8 }, (_, index) => index + 1)

interface ListSummary {
  id: number
  name: string
  mode: 'strict' | 'loose'
  issue_count: number
  active_count: number
  read_count: number
  preview_issue_ids: number[]
}

function previewIds(listId: number): number[] {
  return Array.from({ length: PREVIEWS_PER_LIST }, (_, index) => listId * 10 + index + 1)
}

const LISTS: ListSummary[] = LIST_IDS.map((id) => ({
  id,
  name: `Budget List ${id}`,
  mode: id % 2 === 0 ? 'strict' : 'loose',
  issue_count: 40 + id,
  active_count: 38 + id,
  read_count: id,
  preview_issue_ids: previewIds(id),
}))

function entry(issueId: number, position: number, listId: number) {
  return {
    id: position,
    position,
    issue_id: issueId,
    thread_id: 500 + issueId,
    series_name: `Budget Series ${issueId}`,
    issue_number: String(position),
    status: 'unread',
    gate: 'none',
    skipped: false,
    availability: 'available',
    list_id: listId,
  }
}

function readerView(listId: number) {
  const summary = LISTS.find((list) => list.id === listId)
  if (!summary) throw new Error(`unexpected list ${listId}`)
  return {
    list_id: listId,
    name: summary.name,
    mode: summary.mode,
    entries: summary.preview_issue_ids.map((issueId, index) => entry(issueId, index + 1, listId)),
  }
}

function listDetail(listId: number) {
  const summary = LISTS.find((list) => list.id === listId)
  if (!summary) throw new Error(`unexpected list ${listId}`)
  return {
    ...readerView(listId),
    id: listId,
    user_id: 1,
    description: 'Synthetic integrated budget list',
    issue_count: summary.issue_count,
    created_at: '2026-12-12T00:00:00Z',
    updated_at: '2026-12-12T00:00:00Z',
    list_version: 1,
    source_revision_sha: null,
    source_content_hash: null,
    selections: null,
    overlap_decisions: null,
  }
}

function cardFor(issueId: number) {
  return {
    issue_id: issueId,
    thread_id: 500 + issueId,
    thread_title: `Budget Series ${issueId}`,
    issue_number: '1',
    status: 'unread',
    rating: null,
    mapping_state: 'confirmed',
    has_confirmed_identity: true,
    // Stored provider URL is the medium asset; compact surfaces must ask for
    // scale_small instead of binding this value directly (#6722).
    cover_image_url: coverUrl(issueId, 'scale_medium'),
  }
}

interface ReadingListApiLog {
  readerCalls: number[]
  cardBodies: number[][]
  listGets: number
  apiPaths: string[]
}

async function mockReadingListApis(page: Page): Promise<ReadingListApiLog> {
  const log: ReadingListApiLog = { readerCalls: [], cardBodies: [], listGets: 0, apiPaths: [] }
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
      // SAFETY: this route only receives the bounded card batch body; the
      // fixture reads its required issue_ids array.
      const body = request.postDataJSON() as { issue_ids: number[] }
      log.cardBodies.push(body.issue_ids)
      return json({ items: body.issue_ids.map(cardFor) })
    }
    const readerMatch = path.match(/\/reading-lists\/(\d+)\/reader$/)
    if (readerMatch) {
      const listId = Number(readerMatch[1])
      log.readerCalls.push(listId)
      return json(readerView(listId))
    }
    const detailMatch = path.match(/\/reading-lists\/(\d+)$/)
    if (detailMatch && request.method() === 'GET') {
      const listId = Number(detailMatch[1])
      if (!LIST_IDS.includes(listId)) return json({ detail: 'Unknown list' }, 404)
      return json(listDetail(listId))
    }
    if (path.endsWith('/reading-lists')) {
      log.listGets += 1
      return json(LISTS.map((list) => ({ ...list, description: null, updated_at: '2026-12-12T00:00:00Z' })))
    }
    if (path.endsWith('/sharedDefinition')) return json({ definition: null })
    if (path.endsWith('/globalCblDefinitions')) {
      return json({ definitions: [], next_page_token: null })
    }
    // The list editor mounts the New releases section, which reads both.
    if (path.endsWith('/releases/sources/candidates')) return json({ candidates: [] })
    if (path.endsWith('/releases/sources')) return json([])
    if (path.endsWith('/cblSources')) {
      return json({
        scope: 'folder', folder: '', query: null, breadcrumbs: [], folders: [], items: [],
        page: 1, page_size: 24, total: 0, catalog_total: 0, total_pages: 1,
        has_next: false, has_previous: false,
      })
    }
    if (path.endsWith('/reading-graph')) {
      return json({
        status: 'ok', cycles: [], cyclic_issue_ids: [], repairs: [],
        affected_lists: [], affected_threads: [], unresolved_reference_count: 0,
      })
    }
    if (path.endsWith('/reader-context')) return json(null)
    if (path.endsWith('/comicvine')) return json(null)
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

/** Every requested provider cover belongs to the expected owned issue set. */
function expectOnlyOwnedCovers(ledger: CoverLedger, ownedIssueIds: readonly number[]): void {
  const owned = new Set(ownedIssueIds)
  for (const request of ledger.requests) {
    expect(request.issueId, `unexpected provider URL ${request.url}`).not.toBeNull()
    expect(request.issueId !== null && owned.has(request.issueId), `cross-issue substitution ${request.url}`).toBe(true)
  }
}

/** No proxy, no automatic provider metadata refresh, no rehosting. */
function expectDirectProviderOnly(apiPaths: readonly string[]): void {
  expect(apiPaths.filter((path) => path.includes('/images/proxy'))).toEqual([])
  expect(apiPaths.filter((path) => path.includes('metadata:refresh'))).toEqual([])
  expect(apiPaths.filter((path) => path.includes('/comicvine/search'))).toEqual([])
}

test.describe('Issue #6725: integrated cover request budgets', () => {
  test('Reading Lists index hydrates at most 30 exact previews and opens the full reader only on request', async ({ browser }) => {
    const context = await browser.newContext({ viewport: { width: 1280, height: 1200 } })
    const page = await context.newPage()
    const ledger = await installCoverRoutes(page)
    const log = await mockReadingListApis(page)

    await page.goto('/reading-lists', { waitUntil: 'domcontentloaded' })
    const gallery = page.getByTestId('reading-list-index-gallery')
    await expect(gallery.getByRole('link', { name: /Budget List 6/ })).toBeVisible()
    // Both saved list modes render from the same bounded summary projection.
    await expect(gallery.getByText('Strict order').first()).toBeVisible()
    await expect(gallery.getByText('Loose order').first()).toBeVisible()

    // Six visible cards ask for exactly one bounded card batch: five exact
    // previews each, never a full reader projection.
    await expect.poll(() => log.cardBodies.length).toBe(1)
    const visiblePreviewIds = LISTS.slice(0, LISTS_PER_PAGE)
      .flatMap((list) => list.preview_issue_ids)
      .sort((a, b) => a - b)
    expect(log.cardBodies[0]).toEqual(visiblePreviewIds)
    expect(new Set(log.cardBodies[0]).size).toBe(LISTS_PER_PAGE * PREVIEWS_PER_LIST)
    expect(log.cardBodies[0].length).toBeLessThanOrEqual(30)
    expect(log.readerCalls).toEqual([])

    // The strip is compact: every requested URL is the provider's scale_small
    // variant of an exact visible preview, never the stored medium URL.
    await expect.poll(() => ledger.requests.length).toBe(visiblePreviewIds.length)
    expectOnlyOwnedCovers(ledger, visiblePreviewIds)
    for (const request of ledger.requests) expect(request.variant).toBe('scale_small')
    expect(new Set(ledger.urls())).toEqual(new Set(visiblePreviewIds.map((id) => coverUrl(id, 'scale_small'))))

    // Stable 44x66 geometry for the compact strip.
    const firstCover = gallery.locator('[data-testid="reading-list-cover-strip"] img').first()
    const box = await firstCover.boundingBox()
    expect(box).not.toBeNull()
    expect(Math.round(box?.width ?? 0)).toBe(44)
    expect(Math.round(box?.height ?? 0)).toBe(66)

    // Opening a list still uses the canonical full reader. Its transit stops
    // and cover strips are compact surfaces and stay scale_small; the reader's
    // per-entry direct-read cards are the standard surface (#6722) and request
    // their own scale_medium variant. Neither may download original album art.
    // (The earlier blanket scale_small check over every reader-phase request
    // only passed while the card batch had not resolved yet; the medium
    // initiator is ReaderIssueActions' standard card, asserted via DOM below.)
    await gallery.getByRole('link', { name: /Budget List 1/ }).click()
    await expect(page).toHaveURL(/\/reading-lists\/1$/)
    const beforeReader = ledger.requests.length
    await page.getByRole('button', { name: 'Read this list' }).click()
    await expect.poll(() => log.readerCalls).toEqual([1])
    await expect(page.getByTestId('reading-list-transit-map')).toBeVisible()
    const readerRequests = ledger.requests.slice(beforeReader)
    for (const request of readerRequests) {
      expect(previewIds(1), `cross-issue substitution ${request.url}`).toContain(request.issueId)
      expect(['scale_small', 'scale_medium'], `unexpected reader variant ${request.url}`).toContain(request.variant)
    }
    // Even when the browser serves those exact variants from its warm cache
    // (zero new requests), the transit DOM must bind the compact provider URL.
    const transitSources = await page.getByTestId('reading-list-transit-map')
      .locator('img')
      .evaluateAll((images) => images.map((image) => image.getAttribute('src') ?? ''))
    expect(transitSources.length).toBeGreaterThan(0)
    for (const source of transitSources) {
      expect(source).toMatch(/\/scale_small\//)
      expect(source).not.toMatch(/\/original\//)
    }
    // The scale_medium initiator is the per-entry standard direct-read card:
    // one such card per reader entry, each bound to its exact issue's medium
    // asset and never to another issue or the original.
    const standardCards = page.locator('[data-testid="comic-issue-reading-card"] img')
    await expect.poll(() => standardCards.count()).toBe(previewIds(1).length)
    const standardSources = await standardCards.evaluateAll(
      (images) => images.map((image) => image.getAttribute('src') ?? ''),
    )
    expect(new Set(standardSources)).toEqual(
      new Set(previewIds(1).map((id) => coverUrl(id, 'scale_medium'))),
    )
    expect(ledger.requests.filter((request) => request.variant === 'original')).toEqual([])

    expectDirectProviderOnly(log.apiPaths)
    await context.close()
  })

  test('library results stay lazy: distant covers are not requested before scroll', async ({ browser }) => {
    const context = await browser.newContext({ viewport: { width: 1100, height: 620 } })
    const page = await context.newPage()
    const ledger = await installCoverRoutes(page)
    const apiPaths: string[] = []
    const PAGE_SIZE = 25
    const PAGES = 3
    const items = Array.from({ length: PAGE_SIZE * PAGES }, (_, index) => ({
      issue_id: 7000 + index,
      thread_id: 8000 + index,
      thread_title: `Lazy Budget Series ${index}`,
      issue_number: String(index + 1),
      status: 'unread',
      position: index + 1,
      image_url: coverUrl(7000 + index, 'scale_medium'),
      effective_tags: [],
      facets: [],
    }))
    await page.addInitScript(() => localStorage.setItem('auth_token', 'issue-6725-fixture-token'))
    await page.route('**/api/**', async (route) => {
      const request = route.request()
      const url = new URL(request.url())
      const path = url.pathname
      apiPaths.push(`${request.method()} ${path}`)
      const json = (body: unknown, status = 200) =>
        route.fulfill({ status, contentType: 'application/json', body: JSON.stringify(body) })
      if (path.endsWith('/auth/me')) {
        return json({ id: 1, username: 'issue-6725-qa', email: 'qa@example.invalid', is_admin: false })
      }
      if (path.endsWith('/auth/csrf')) return json({ csrf_token: 'fixture-csrf' })
      if (path.endsWith('/auth/refresh')) {
        return json({ access_token: 'issue-6725-fixture-token', refresh_token: 'fixture-refresh' })
      }
      if (path.endsWith('/v2/threads') && request.method() === 'GET') {
        return json({ threads: [], active_count: 0, next_page_token: null, filtered_count: 0 })
      }
      if (path.endsWith('/readingSessions') && request.method() === 'GET') {
        return json({ sessions: [], next_page_token: null })
      }
      if (path.endsWith('/library/facets')) return json({ groups: [] })
      if (path.endsWith('/library/issueMatches')) {
        const start = url.searchParams.get('page_token') == null ? 0 : Number(url.searchParams.get('page_token'))
        const end = Math.min(start + PAGE_SIZE, items.length)
        return json({
          items: items.slice(start, end),
          next_page_token: end < items.length ? String(end) : null,
          scope: 'queue',
        })
      }
      return json({})
    })

    await page.goto('/queue', { waitUntil: 'domcontentloaded' })
    const toggle = page.getByTestId('library-search-toggle')
    if ((await toggle.getAttribute('aria-expanded')) !== 'true') await toggle.click()
    await expect(page.getByTestId('library-search-result').first()).toBeVisible({ timeout: 20000 })
    for (let loaded = 1; loaded < PAGES; loaded += 1) {
      await page.evaluate(() => {
        const button = document.querySelector('[data-testid="library-search-load-more"]')
        if (button instanceof HTMLButtonElement) button.click()
      })
      await expect(page.getByTestId('library-search-result')).toHaveCount(PAGE_SIZE * (loaded + 1))
    }
    await page.evaluate(() => window.scrollTo(0, 0))
    await expect.poll(() => ledger.requests.length).toBeGreaterThan(0)
    await page.waitForFunction(() => {
      const first = document.querySelector('[data-testid="library-search-result"] img')
      return first instanceof HTMLImageElement && first.complete && first.naturalWidth > 0
    })

    // The last third of the ~5000px list is far outside Chromium's lazy
    // preload distance: no request may exist before scrolling there.
    expect(ledger.requests.filter((request) => (request.issueId ?? 0) >= 7000 + 50)).toEqual([])
    expect(ledger.requests.length).toBeLessThan(PAGE_SIZE * PAGES)
    for (const request of ledger.requests) expect(request.variant).toBe('scale_small')

    const lastResult = page.getByTestId('library-search-result').last()
    await lastResult.scrollIntoViewIfNeeded()
    await expect.poll(() => ledger.requests.some((request) => request.issueId === 7000 + PAGE_SIZE * PAGES - 1)).toBe(true)
    expectDirectProviderOnly(apiPaths)
    await context.close()
  })
})
