/**
 * Issue #6645: owned Library search layout and browse-state round trip.
 *
 * The panel is mounted by the Queue page. These checks run in Chromium at the
 * desktop width and at the 320/390 phone widths that the issue names, with the
 * two read-only library endpoints intercepted so the evidence is deterministic:
 *
 * - wide results sit beside the existing search/facet controls;
 * - narrow rows stay inside the viewport with the title/number before metadata;
 * - the cover frame keeps one stable size for real art and the text fallback;
 * - keyset pages append in server order without duplicate rows;
 * - a details round trip restores query, filters, selected row and focus;
 * - empty collection, filtered no-match and a failed request stay distinct
 *   with a scoped Retry;
 * - browsing never writes Roll pending state or mutates Roll/Queue resources.
 */
import { expect, type Page } from '@playwright/test'
import { test } from './fixtures'
import { createThread } from './helpers'

const DESKTOP_VIEWPORT = { width: 1280, height: 900 }
const PHONE_WIDTHS = [320, 390]

const COVER_ART =
  'data:image/svg+xml;base64,' +
  Buffer.from(
    '<svg xmlns="http://www.w3.org/2000/svg" width="400" height="600">' +
      '<rect width="400" height="600" fill="#9cdbe9"/></svg>',
  ).toString('base64')

const FACETS = {
  groups: [
    {
      kind: 'character',
      values: [{ kind: 'character', value: '11', name: 'Batman', count: 3 }],
    },
    { kind: 'team', values: [] },
    { kind: 'creator', values: [] },
    { kind: 'story_arc', values: [] },
    {
      kind: 'tag',
      values: [{ kind: 'tag', value: '4', name: 'Favourite', count: 1 }],
    },
  ],
  query: null,
}

function searchItem(
  issueId: number,
  issueNumber: string,
  title: string,
  imageUrl: string | null,
  threadId = issueId * 2,
) {
  return {
    issue_id: issueId,
    thread_id: threadId,
    thread_title: title,
    issue_number: issueNumber,
    status: 'unread',
    position: issueId,
    image_url: imageUrl,
    effective_tags: [],
    facets: [{ kind: 'character', value: '11', name: 'Batman' }],
  }
}

function buildPages(threadId: number) {
  return {
    one: {
      items: [
        searchItem(10, '1', 'Batman', COVER_ART, threadId),
        searchItem(12, '2', 'Detective Comics', null),
      ],
      next_page_token: 'page-2',
      scope: 'queue',
    },
    two: {
      // Issue 12 repeats on purpose: the reader must never see it twice.
      items: [
        searchItem(12, '2', 'Detective Comics', null),
        searchItem(13, '3', 'Robin', null),
      ],
      next_page_token: null,
      scope: 'queue',
    },
  }
}

async function installLibraryRoutes(page: Page, threadId = 20): Promise<void> {
  const pages = buildPages(threadId)
  await page.route('**/v2/library/facets*', (route) => route.fulfill({ json: FACETS }))
  await page.route('**/v2/library/issueMatches*', (route) => {
    const token = new URL(route.request().url()).searchParams.get('page_token')
    return route.fulfill({ json: token === 'page-2' ? pages.two : pages.one })
  })
}

async function openPanel(page: Page): Promise<void> {
  const toggle = page.getByTestId('library-search-toggle')
  if ((await toggle.getAttribute('aria-expanded')) !== 'true') await toggle.click()
  await expect(page.getByRole('heading', { name: 'Characters' })).toBeVisible()
}

async function openQueueWithPanel(page: Page): Promise<void> {
  await page.goto('/queue', { waitUntil: 'domcontentloaded' })
  await expect(page.getByRole('button', { name: 'Add Series' }).first()).toBeVisible()
  await openPanel(page)
}

/**
 * A facet chip inside the panel's filter column.
 *
 * Scoped to the filters region so the Queue card's own `Open <series>` button
 * can never match the same accessible name in strict mode.
 */
function facetChip(page: Page, name: RegExp | string) {
  return page.getByTestId('library-search-filters').getByRole('button', { name })
}

function readOverflow(page: Page) {
  return page.evaluate(() => ({
    scrollWidth: document.documentElement.scrollWidth,
    clientWidth: document.documentElement.clientWidth,
  }))
}

test.describe('Issue #6645: owned Library search layout', () => {
  test('desktop keeps results beside the controls and appends pages in order', async ({
    authenticatedPage: page,
  }) => {
    await page.setViewportSize(DESKTOP_VIEWPORT)
    await installLibraryRoutes(page)

    // Observe every library request from the first unfiltered load onward: the
    // listener is registered before the panel opens so the initial page is
    // recorded, not just the requests each later action triggers.
    const writes: string[] = []
    const libraryRequests: URL[] = []
    page.on('request', (request) => {
      const url = new URL(request.url())
      const path = url.pathname
      if (path.startsWith('/api/v2/library/')) libraryRequests.push(url)
      if (
        request.method() !== 'GET' &&
        (path.startsWith('/api/v2/roll') ||
          path.startsWith('/api/v2/queue') ||
          path.startsWith('/api/v2/issues'))
      ) {
        writes.push(`${request.method()} ${path}`)
      }
    })

    await openQueueWithPanel(page)

    // Seed Roll's browser-owned state after the page load: the authenticated
    // fixture re-runs its init script on every navigation and that script
    // clears localStorage, so a pre-navigation seed could never be observed.
    await page.evaluate(() => {
      sessionStorage.setItem('comicpile:roll-pending-selection:e2e', '{"threadId":99}')
      localStorage.setItem('comic_pile_last_session_id_e2e', '99')
    })

    const filters = await page.getByTestId('library-search-filters').boundingBox()
    const results = await page.getByTestId('library-search-results').boundingBox()
    expect(filters).not.toBeNull()
    expect(results).not.toBeNull()
    expect(results!.x).toBeGreaterThanOrEqual(filters!.x + filters!.width - 1)

    // Provider facets and editable tags are separate controls.
    await expect(facetChip(page, /Batman/)).toBeVisible()
    await expect(facetChip(page, /Favourite/)).toBeVisible()

    await facetChip(page, /Batman/).click()
    await expect(page.getByTestId('library-search-active-count')).toHaveText('1 active')
    await expect(page.getByTestId('library-search-result')).toHaveCount(2)

    await page.getByTestId('library-search-load-more').click()
    await expect(page.getByTestId('library-search-result')).toHaveCount(3)
    const ids = await page
      .getByTestId('library-search-result')
      .evaluateAll((rows) => rows.map((row) => row.getAttribute('data-issue-id')))
    expect(ids).toEqual(['10', '12', '13'])

    // One bounded request per action: no per-tile provider lookup and the
    // continuation token, not an offset or a reordered local list, drives paging.
    const matchRequests = libraryRequests.filter((url) => url.pathname.endsWith('/issueMatches'))
    expect(matchRequests.map((url) => url.searchParams.get('limit'))).toEqual([
      '25',
      '25',
      '25',
    ])
    expect(matchRequests[2].searchParams.get('page_token')).toBe('page-2')
    const facetRequests = libraryRequests.filter((url) => url.pathname.endsWith('/facets'))
    expect(facetRequests.map((url) => url.searchParams.get('limit'))).toEqual(['12'])

    const overflow = await readOverflow(page)
    expect(overflow.scrollWidth).toBeLessThanOrEqual(overflow.clientWidth + 1)

    await page.getByTestId('library-search-clear').click()
    await expect(page.getByTestId('library-search-input')).toHaveValue('')
    await expect(page.getByTestId('library-search-active-count')).toHaveCount(0)

    // Roll's browser-owned pending state is untouched by browsing.
    expect(
      await page.evaluate(() => sessionStorage.getItem('comicpile:roll-pending-selection:e2e')),
    ).toBe('{"threadId":99}')
    expect(
      await page.evaluate(() => localStorage.getItem('comic_pile_last_session_id_e2e')),
    ).toBe('99')
    expect(writes).toEqual([])
  })

  for (const width of PHONE_WIDTHS) {
    test(`${width}px keeps compact rows contained with a stable cover frame`, async ({
      authenticatedPage: page,
    }) => {
      await page.setViewportSize({ width, height: 800 })
      await installLibraryRoutes(page)
      await openQueueWithPanel(page)

      await expect(page.getByTestId('library-search-result')).toHaveCount(2)
      const overflow = await readOverflow(page)
      expect(overflow.clientWidth).toBe(width)
      expect(overflow.scrollWidth).toBeLessThanOrEqual(overflow.clientWidth + 1)

      const filters = await page.getByTestId('library-search-filters').boundingBox()
      const results = await page.getByTestId('library-search-results').boundingBox()
      expect(filters).not.toBeNull()
      expect(results).not.toBeNull()
      // Narrow layout stacks: the matches region starts below the filters.
      expect(results!.y).toBeGreaterThanOrEqual(filters!.y + filters!.height - 1)

      const firstRow = page.getByTestId('library-search-result').first()
      const link = firstRow.getByRole('link')
      const metadata = firstRow.locator('p').first()
      const linkBox = await link.boundingBox()
      const metadataBox = await metadata.boundingBox()
      expect(linkBox).not.toBeNull()
      expect(metadataBox).not.toBeNull()
      // Title and issue number come before secondary facet/tag metadata.
      expect(linkBox!.y + linkBox!.height).toBeLessThanOrEqual(metadataBox!.y + 1)

      const artFrame = await page
        .locator('[data-testid="comic-issue-cover"]')
        .first()
        .boundingBox()
      const fallbackFrame = await page
        .locator(
          '[data-testid="comic-issue-cover"]:has([data-testid="comic-issue-cover-placeholder"])',
        )
        .first()
        .boundingBox()
      expect(artFrame).not.toBeNull()
      expect(fallbackFrame).not.toBeNull()
      const expectedWidth = width >= 640 ? 48 : 40
      expect(artFrame!.width).toBeCloseTo(expectedWidth, 0)
      expect(fallbackFrame!.width).toBeCloseTo(expectedWidth, 0)
      expect(fallbackFrame!.height).toBeCloseTo(artFrame!.height, 0)

      await expect(
        page.locator(
          '[data-testid="comic-issue-cover"]:has([data-testid="comic-issue-cover-placeholder"])',
        ).first(),
      ).toContainText('No cover')
      // The real art keeps the exact provider URL; no per-tile lookup rewrites it.
      await expect(
        page.locator('[data-testid="comic-issue-cover"] img').first(),
      ).toHaveAttribute('src', COVER_ART)
    })
  }

  test('distinguishes failed, empty collection and filtered no-match states', async ({
    authenticatedPage: page,
    allowExpectedBrowserFailures,
  }) => {
    await page.setViewportSize(DESKTOP_VIEWPORT)
    // The deliberate 400 is the assertion under test, so its console noise is
    // an expected browser failure rather than a health-check defect.
    allowExpectedBrowserFailures.allow({ category: 'console', message: '400 (Bad Request)' })
    allowExpectedBrowserFailures.allow({
      category: 'console',
      message: 'API Error: /v2/library/issueMatches',
    })
    allowExpectedBrowserFailures.allow({
      category: 'console',
      message: 'API Validation Error Details: {status: 400',
    })
    let state: 'failed' | 'empty' = 'failed'
    await page.route('**/v2/library/facets*', (route) => route.fulfill({ json: FACETS }))
    await page.route('**/v2/library/issueMatches*', (route) => {
      if (state === 'failed') {
        // A deterministic client error: no transient retry loop in the app.
        return route.fulfill({ status: 400, json: { detail: 'bad request' } })
      }
      return route.fulfill({ json: { items: [], next_page_token: null, scope: 'queue' } })
    })

    await openQueueWithPanel(page)
    const searchAlert = page.getByRole('alert').filter({ hasText: 'Search failed' })
    await expect(searchAlert).toBeVisible()

    state = 'empty'
    await searchAlert.getByRole('button', { name: 'Retry' }).click()
    await expect(page.getByTestId('library-search-empty-collection')).toContainText(
      /No owned comics in your Queue yet/,
    )

    await facetChip(page, /Batman/).click()
    await expect(page.getByTestId('library-search-empty')).toContainText(
      /No owned comics match/,
    )
    await expect(page.getByTestId('library-search-empty-collection')).toHaveCount(0)
  })

  test('returns from details to the exact row, query and filters with focus', async ({
    authenticatedPage: page,
  }) => {
    await page.setViewportSize(DESKTOP_VIEWPORT)
    // A real thread so the details route is a genuine round trip, not a stub.
    const thread = await createThread(page, {
      title: 'Batman',
      issues_remaining: 1,
      total_issues: 1,
    })
    await installLibraryRoutes(page, thread.id)
    await openQueueWithPanel(page)

    await page.getByTestId('library-search-input').fill('Bat')
    await expect(facetChip(page, /Batman/)).toBeVisible()
    await facetChip(page, /Batman/).click()
    const link = page.getByRole('link', { name: 'Batman #1' })
    await expect(link).toBeVisible()
    await link.focus()
    await page.keyboard.press('Enter')
    await page.waitForURL(`**/thread/${thread.id}`)

    await page.goBack({ waitUntil: 'domcontentloaded' })
    await expect(page.getByTestId('library-search-input')).toHaveValue('Bat')
    await expect(facetChip(page, /Batman/)).toHaveAttribute('aria-pressed', 'true')
    const restored = page.getByRole('link', { name: 'Batman #1' })
    await expect(restored).toBeFocused()
    await expect(restored.locator('xpath=ancestor::li')).toHaveAttribute(
      'aria-current',
      'true',
    )
  })
})
