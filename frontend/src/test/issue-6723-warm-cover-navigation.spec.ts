/**
 * Issue #6723: warm cross-screen cover navigation.
 *
 * An exact provider variant that already painted must not fall back to a
 * spinner and a 300 ms opacity fade when the reader returns to it. This spec
 * loads the Reading Lists index strip, visits another screen, and returns.
 * The revisit response is held so only the shared warm cache can explain an
 * immediately visible strip cover. Cold loads keep the normal spinner path.
 */
import { expect, test, type Page } from '@playwright/test'

const COVER_ORIGIN = 'https://comicvine.gamespot.com'
const STORED_COVER = (issueId: number) =>
  `${COVER_ORIGIN}/a/uploads/scale_medium/1/2/${issueId}-cover.jpg`
const COMPACT_COVER = (issueId: number) =>
  `${COVER_ORIGIN}/a/uploads/scale_small/1/2/${issueId}-cover.jpg`

const ISSUE_IDS = [10, 20]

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
    is_checkpoint: false,
    availability: 'available',
    checkpoint_target_issue_ids: [],
  }
}

const READER = {
  list_id: 7,
  name: 'Warm Navigation List',
  mode: 'loose',
  entries: ISSUE_IDS.map((issueId, index) => entry(issueId, index + 1)),
}

const DETAIL = {
  ...READER,
  id: 7,
  user_id: 1,
  description: null,
  issue_count: ISSUE_IDS.length,
  created_at: '2026-12-12T00:00:00Z',
  updated_at: '2026-12-12T00:00:00Z',
  list_version: 1,
  source_revision_sha: null,
  source_content_hash: null,
  selections: null,
  overlap_decisions: null,
}

const SUMMARY = {
  id: 7,
  name: READER.name,
  description: null,
  mode: READER.mode,
  issue_count: ISSUE_IDS.length,
  active_count: ISSUE_IDS.length,
  read_count: 0,
  preview_issue_ids: ISSUE_IDS,
  updated_at: '2026-12-12T00:00:00Z',
}

const CARDS = ISSUE_IDS.map((issueId) => ({
  issue_id: issueId,
  thread_id: 500 + issueId,
  thread_title: `Warm Series ${issueId}`,
  issue_number: '1',
  status: 'unread',
  rating: null,
  mapping_state: 'confirmed',
  has_confirmed_identity: true,
  cover_image_url: STORED_COVER(issueId),
}))

/** Serve the first request for each URL at once; hold revisits long enough to
 *  prove the warm render did not wait for them. */
async function mockSurfaces(page: Page) {
  const imageRequests: string[] = []
  const seen = new Set<string>()
  await page.addInitScript(() => {
    localStorage.setItem('auth_token', 'issue-6723-fixture-token')
  })
  await page.route(`${COVER_ORIGIN}/a/uploads/**`, async (route) => {
    const url = route.request().url()
    imageRequests.push(url)
    if (seen.has(url)) {
      await new Promise((resolve) => setTimeout(resolve, 2500))
    } else {
      seen.add(url)
    }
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
      return json({ id: 1, username: 'issue-6723-qa', email: 'qa@example.invalid', is_admin: false })
    }
    if (path.endsWith('/auth/csrf')) return json({ csrf_token: 'fixture-csrf' })
    if (path.endsWith('/auth/refresh')) {
      return json({ access_token: 'issue-6723-fixture-token', refresh_token: 'fixture-refresh' })
    }
    if (request.method() === 'POST' && path.endsWith('/issues/cards')) {
      return json({ items: CARDS })
    }
    if (path.endsWith('/reading-lists/7/reader')) return json(READER)
    if (path.endsWith('/reading-lists/7')) return json(DETAIL)
    if (path.endsWith('/reading-lists')) return json([SUMMARY])
    if (path.endsWith('/globalCblDefinitions')) return json({ definitions: [], next_page_token: null })
    if (path.endsWith('/shared-definition')) return json({ definition: null })
    if (path.endsWith('/reading-graph')) {
      return json({
        status: 'ok',
        cycles: [],
        cyclic_issue_ids: [],
        repairs: [],
        affected_lists: [],
        affected_threads: [],
        unresolved_reference_count: 0,
      })
    }
    if (path.endsWith('/cblSources')) {
      return json({
        scope: 'folder', folder: '', query: null, breadcrumbs: [], folders: [], items: [],
        page: 1, page_size: 24, total: 0, catalog_total: 0, total_pages: 1,
        has_next: false, has_previous: false,
      })
    }
    return json({})
  })
  return { imageRequests }
}

test.describe('Issue #6723: warm cover navigation', () => {
  test('revisiting the same exact variant paints without spinner or fade', async ({ browser }) => {
    const context = await browser.newContext({ viewport: { width: 1280, height: 900 } })
    const page = await context.newPage()
    const network = await mockSurfaces(page)

    await page.goto('/reading-lists', { waitUntil: 'domcontentloaded' })
    const gallery = page.getByTestId('reading-list-index-gallery')
    const strip = gallery.getByTestId('reading-list-cover-strip')
    await expect(strip.getByRole('img')).toHaveCount(ISSUE_IDS.length)
    // Wait for the first paint of the strip covers, which records the exact
    // compact variants as warm.
    await expect.poll(() => network.imageRequests.length).toBe(ISSUE_IDS.length)
    expect(network.imageRequests.sort()).toEqual(ISSUE_IDS.map(COMPACT_COVER).sort())

    // Visit a different screen and return to the gallery. The exact compact
    // variants are retained, so the revisit must paint immediately instead of
    // waiting for the deliberately delayed second network response.
    await gallery.getByRole('link', { name: /Warm Navigation List/ }).click()
    await expect(page).toHaveURL(/\/reading-lists\/7$/)
    await page.getByRole('link', { name: 'All Reading Lists' }).click()
    await expect(page).toHaveURL(/\/reading-lists$/)

    const revisited = page.getByTestId('reading-list-cover-strip')
    await expect(revisited.getByRole('img')).toHaveCount(ISSUE_IDS.length)
    await expect(revisited.locator('[role="status"]')).toHaveCount(0, { timeout: 700 })
    for (const cover of await revisited.getByRole('img').all()) {
      await expect(cover).toHaveClass(/opacity-100/, { timeout: 700 })
      await expect(cover).not.toHaveClass(/opacity-0/)
    }

    // Revisits ask for the same exact provider variant; no original art and no
    // different issue substituted for the warm surface.
    expect(new Set(network.imageRequests.map((url) => url.replace('scale_small', 'scale_medium'))))
      .toEqual(new Set(ISSUE_IDS.map(STORED_COVER)))

    await context.close()
  })
})
