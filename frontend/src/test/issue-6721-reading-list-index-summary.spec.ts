/**
 * Issue #6721: the Reading Lists index renders bounded list summaries.
 *
 * Six visible lists used to open six full reader projections (loading Option
 * inputs and the eligibility graph each time) and hydrate every entry just to
 * draw five covers. This spec proves the browser network shape:
 * - one owned collection read, zero `/reader` calls on the index;
 * - at most one bounded `POST /issues/cards` for the visible preview ids;
 * - no hidden-page or whole-list hydration;
 * - opening one list still uses the canonical full reader.
 */
import { expect, test, type Page } from '@playwright/test'

const LISTS_PER_PAGE = 6
const PREVIEWS = 5
const COVER_ORIGIN = 'https://comicvine.gamespot.com'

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
  return Array.from({ length: PREVIEWS }, (_, index) => listId * 10 + index + 1)
}

const LISTS: ListSummary[] = Array.from({ length: 8 }, (_, index) => {
  const id = index + 1
  return {
    id,
    name: `Summary List ${id}`,
    mode: id % 2 === 0 ? 'strict' : 'loose',
    // Hundreds of entries in the real report: the index must never project
    // them. Only the exact preview ids below may be hydrated.
    issue_count: 240 + id,
    active_count: 230 + id,
    read_count: id,
    preview_issue_ids: previewIds(id),
  }
})

function coverFor(issueId: number): string {
  return `${COVER_ORIGIN}/a/uploads/scale_medium/1/2/${issueId}-cover.jpg`
}

function cardFor(issueId: number) {
  return {
    issue_id: issueId,
    thread_id: 5000 + issueId,
    thread_title: `Summary Series ${issueId}`,
    issue_number: '1',
    status: 'unread',
    rating: null,
    mapping_state: 'confirmed',
    has_confirmed_identity: true,
    cover_image_url: coverFor(issueId),
  }
}

function readerView(listId: number) {
  const summary = LISTS.find((list) => list.id === listId)
  if (!summary) throw new Error(`unexpected list ${listId}`)
  return {
    list_id: listId,
    name: summary.name,
    mode: summary.mode,
    entries: summary.preview_issue_ids.map((issueId, index) => ({
      id: index + 1,
      position: index + 1,
      issue_id: issueId,
      thread_id: 5000 + issueId,
      series_name: `Summary Series ${issueId}`,
      issue_number: '1',
      status: 'unread',
      gate: 'none',
      skipped: false,
      availability: 'available',
    })),
  }
}

async function mockApi(page: Page) {
  const readerCalls: number[] = []
  const cardBodies: number[][] = []
  const listGets: number[] = []

  await page.addInitScript(() => {
    localStorage.setItem('auth_token', 'issue-6721-fixture-token')
  })
  await page.route(`${COVER_ORIGIN}/a/uploads/**`, async (route) => {
    await route.fulfill({
      status: 200,
      contentType: 'image/svg+xml',
      body: '<svg xmlns="http://www.w3.org/2000/svg" width="80" height="120"><rect width="80" height="120" fill="#334455"/></svg>',
    })
  })
  await page.route('**/api/**', async (route) => {
    const request = route.request()
    const path = new URL(request.url()).pathname
    const json = (body: unknown, status = 200) =>
      route.fulfill({ status, contentType: 'application/json', body: JSON.stringify(body) })

    if (path.endsWith('/auth/me')) {
      return json({ id: 1, username: 'issue-6721-qa', email: 'qa@example.invalid', is_admin: false })
    }
    if (path.endsWith('/auth/csrf')) return json({ csrf_token: 'fixture-csrf' })
    if (path.endsWith('/auth/refresh')) {
      return json({ access_token: 'issue-6721-fixture-token', refresh_token: 'fixture-refresh' })
    }
    if (request.method() === 'POST' && path.endsWith('/issues/cards')) {
      // SAFETY: the gallery service sends the typed IssueCardsRequest body;
      // this fixture reads only its required issue_ids array.
      const body = request.postDataJSON() as { issue_ids: number[] }
      const ids = body.issue_ids
      cardBodies.push(ids)
      return json({ items: ids.map(cardFor) })
    }
    const readerMatch = path.match(/\/reading-lists\/(\d+)\/reader$/)
    if (readerMatch) {
      const listId = Number(readerMatch[1])
      readerCalls.push(listId)
      return json(readerView(listId))
    }
    const detailMatch = path.match(/\/reading-lists\/(\d+)$/)
    if (detailMatch) {
      const listId = Number(detailMatch[1])
      const summary = LISTS.find((list) => list.id === listId)
      if (!summary) return json({}, 404)
      return json({
        ...readerView(listId),
        id: listId,
        user_id: 1,
        description: null,
        issue_count: summary.issue_count,
        created_at: '2026-12-12T00:00:00Z',
        updated_at: '2026-12-12T00:00:00Z',
        list_version: 1,
        source_revision_sha: null,
        source_content_hash: null,
        selections: null,
        overlap_decisions: null,
      })
    }
    if (path.endsWith('/reading-lists')) {
      listGets.push(Date.now())
      return json(
        LISTS.map((list) => ({
          id: list.id,
          name: list.name,
          description: null,
          mode: list.mode,
          issue_count: list.issue_count,
          active_count: list.active_count,
          read_count: list.read_count,
          preview_issue_ids: list.preview_issue_ids,
          updated_at: '2026-12-12T00:00:00Z',
        })),
      )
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
    return json({})
  })

  return { readerCalls, cardBodies, listGets }
}

function visiblePreviewIds(pageNumber: number): number[] {
  return LISTS.slice((pageNumber - 1) * LISTS_PER_PAGE, pageNumber * LISTS_PER_PAGE)
    .flatMap((list) => list.preview_issue_ids)
    .sort((a, b) => a - b)
}

test.describe('Issue #6721: Reading List index summary projection', () => {
  test('hydrates only visible preview ids without opening full readers', async ({ browser }) => {
    const context = await browser.newContext({ viewport: { width: 1280, height: 900 } })
    const page = await context.newPage()
    const network = await mockApi(page)

    await page.goto('/reading-lists', { waitUntil: 'domcontentloaded' })
    const gallery = page.getByTestId('reading-list-index-gallery')
    await expect(gallery.getByRole('link', { name: /Summary List 6/ })).toBeVisible()

    // Exact progress from the summary, not a reader projection.
    const firstList = gallery.getByRole('link', { name: /Summary List 1/ })
    await expect(firstList.getByText('1 / 231 read')).toBeVisible()
    await expect(firstList.getByRole('progressbar')).toHaveAttribute('aria-valuenow', '1')

    // Zero full readers and exactly one bounded card batch for page one.
    await expect.poll(() => network.cardBodies.length).toBe(1)
    expect(network.readerCalls).toEqual([])
    expect(network.listGets.length).toBeLessThanOrEqual(1)
    const firstPageIds = network.cardBodies[0]
    expect(firstPageIds).toEqual(visiblePreviewIds(1))
    expect(firstPageIds.length).toBeLessThanOrEqual(LISTS_PER_PAGE * PREVIEWS)
    // Hidden page-two lists never enter the card batch.
    for (const hidden of LISTS.slice(LISTS_PER_PAGE)) {
      for (const issueId of hidden.preview_issue_ids) {
        expect(firstPageIds).not.toContain(issueId)
      }
    }

    // Page two adds exactly its own bounded preview batch.
    await gallery.getByRole('button', { name: 'Next' }).click()
    await expect(gallery.getByRole('link', { name: /Summary List 8/ })).toBeVisible()
    await expect.poll(() => network.cardBodies.length).toBe(2)
    expect(network.cardBodies[1]).toEqual(visiblePreviewIds(2))
    expect(network.readerCalls).toEqual([])

    // Opening one list is the only path that uses the canonical full reader.
    await gallery.getByRole('link', { name: /Summary List 7/ }).click()
    await expect(page).toHaveURL(/\/reading-lists\/7$/)
    await page.getByRole('button', { name: 'Read this list' }).click()
    await expect.poll(() => network.readerCalls).toEqual([7])

    await context.close()
  })

  test('search narrows the gallery without hydrating hidden lists', async ({ browser }) => {
    const context = await browser.newContext({ viewport: { width: 1280, height: 900 } })
    const page = await context.newPage()
    const network = await mockApi(page)

    await page.goto('/reading-lists', { waitUntil: 'domcontentloaded' })
    const gallery = page.getByTestId('reading-list-index-gallery')
    await expect(gallery.getByText('8 saved lists')).toBeVisible()
    await expect.poll(() => network.cardBodies.length).toBe(1)

    await gallery.getByLabel('Search lists I follow').fill('Summary List 3')
    await expect(gallery.getByText('1 of 8 lists match')).toBeVisible()
    const listThree = LISTS[2]
    await expect.poll(() => network.cardBodies.length).toBe(2)
    expect(network.cardBodies[1]).toEqual([...listThree.preview_issue_ids].sort((a, b) => a - b))
    expect(network.readerCalls).toEqual([])

    await context.close()
  })
})
