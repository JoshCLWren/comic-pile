/**
 * Issue #6691: one theme-matched editorial publisher/decade shelf.
 *
 * Runs in Chromium at 390px and desktop, in both resolved appearance modes,
 * with the two read-only Library endpoints intercepted. The fixture contains
 * one qualifying publisher/decade group, a second group, an unknown-date
 * issue and a row without owned cover art, so the evidence proves the shelf is
 * bounded to the first qualifying group, never guesses a decade and never
 * replaces ordinary results.
 *
 * It also proves the shelf adds no request or automatic paging, writes no Roll
 * or reading state, keeps existing issue navigation, exposes keyboard focus and
 * never overflows the viewport.
 */
import { expect, type Page } from '@playwright/test'
import { test } from './fixtures'
import { createThread } from './helpers'

const DESKTOP_VIEWPORT = { width: 1280, height: 900 }
const APPEARANCE_KEY = 'comic-pile-appearance:v1'

/**
 * This branch's Roll page still probes the read-only Roll bootstrap, which is a
 * handled 404 for a sessionless fixture (it renders as an empty projection, not
 * a page error). The shelf makes no such request and writes no Roll state. The
 * allowance becomes unused once the bootstrap retirement lands; it never hides
 * a failure from this spec's own requests.
 */
function allowSessionlessRollBootstrap(
  allowExpectedBrowserFailures: {
    allow: (failure: { category: 'console'; message: string }) => void
  },
) {
  allowExpectedBrowserFailures.allow({
    category: 'console',
    message: '/api/v2/roll/bootstrap',
  })
  allowExpectedBrowserFailures.allow({
    category: 'console',
    message: 'status code 404',
  })
}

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

type FixtureItem = {
  issue_id: number
  thread_id: number
  thread_title: string
  issue_number: string
  publisher: string | null
  cover_year: number | null
  image_url: string | null
}

function searchItem(item: FixtureItem) {
  return {
    ...item,
    status: 'unread',
    position: item.issue_id,
    effective_tags: [],
    facets: [{ kind: 'character', value: '11', name: 'Batman' }],
  }
}

/**
 * First qualifying group is DC in the 1980s; Marvel also qualifies but appears
 * later. The unknown-date DC issue must not join the DC group, and the
 * coverless row must not become a shelf cover. Unowned issues never reach this
 * owner-scoped response at all.
 */
function buildItems(threadId: number): FixtureItem[] {
  return [
    { issue_id: 10, thread_id: threadId, thread_title: 'Swamp Thing', issue_number: '21', publisher: 'DC Comics', cover_year: 1984, image_url: COVER_ART },
    { issue_id: 20, thread_id: 220, thread_title: 'X-Men', issue_number: '4', publisher: 'Marvel', cover_year: 1992, image_url: COVER_ART },
    { issue_id: 30, thread_id: 230, thread_title: 'Unknown Date', issue_number: '1', publisher: 'DC Comics', cover_year: null, image_url: COVER_ART },
    { issue_id: 11, thread_id: 111, thread_title: 'Hellblazer', issue_number: '8', publisher: 'DC Comics', cover_year: 1989, image_url: COVER_ART },
    { issue_id: 21, thread_id: 221, thread_title: 'Daredevil', issue_number: '3', publisher: 'Marvel', cover_year: 1993, image_url: COVER_ART },
    { issue_id: 40, thread_id: 240, thread_title: 'No Owned Cover', issue_number: '2', publisher: 'Image', cover_year: 2004, image_url: null },
  ]
}

async function installLibraryRoutes(page: Page, threadId: number): Promise<void> {
  const items = buildItems(threadId).map(searchItem)
  await page.route('**/v2/library/facets*', (route) => route.fulfill({ json: FACETS }))
  await page.route('**/v2/library/issueMatches*', (route) =>
    route.fulfill({ json: { items, next_page_token: null, scope: 'queue' } }),
  )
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

function readOverflow(page: Page) {
  return page.evaluate(() => ({
    scrollWidth: document.documentElement.scrollWidth,
    clientWidth: document.documentElement.clientWidth,
  }))
}

const CASES = [
  { width: 390, mode: 'light' },
  { width: 390, mode: 'dark' },
  { width: DESKTOP_VIEWPORT.width, mode: 'light' },
  { width: DESKTOP_VIEWPORT.width, mode: 'dark' },
] as const

test.describe('Issue #6691: editorial publisher/decade shelf', () => {
  for (const testCase of CASES) {
    test(`${testCase.width}px ${testCase.mode}: bounded shelf keeps results, theme and cost`, async ({
      authenticatedPage: page,
      allowExpectedBrowserFailures,
    }) => {
      allowSessionlessRollBootstrap(allowExpectedBrowserFailures)
      await page.setViewportSize(
        testCase.width === 390
          ? { width: 390, height: 844 }
          : DESKTOP_VIEWPORT,
      )
      // System is the fresh-browser preference, so the emulated OS scheme
      // resolves the same fixture explicitly to Light or Dark without writing
      // a reader setting.
      await page.emulateMedia({ colorScheme: testCase.mode })
      await installLibraryRoutes(page, 20)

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
            path.startsWith('/api/v2/issues') ||
            path.startsWith('/api/v2/readingSessions'))
        ) {
          writes.push(`${request.method()} ${path}`)
        }
      })

      await openQueueWithPanel(page)
      await expect(page.locator('html')).toHaveAttribute('data-appearance-mode', testCase.mode)

      const readTheme = () =>
        page.evaluate(() => ({
          mode: document.documentElement.getAttribute('data-appearance-mode'),
          pageToken: getComputedStyle(document.documentElement)
            .getPropertyValue('--theme-bg-page')
            .trim()
            .toLowerCase(),
        }))
      const expectedTheme = {
        mode: testCase.mode,
        pageToken: testCase.mode === 'light' ? '#faf3e6' : '#14171d',
      }
      expect(await readTheme()).toEqual(expectedTheme)

      // Seed Roll's browser-owned state after load: the fixture init script
      // clears localStorage on navigation, so a pre-navigation seed could not
      // be observed.
      await page.evaluate(() => {
        sessionStorage.setItem('comicpile:roll-pending-selection:e2e', '{"threadId":99}')
        localStorage.setItem('comic_pile_last_session_id_e2e', '99')
      })

      const shelf = page.getByTestId('library-editorial-shelf')
      await expect(shelf).toBeVisible()
      await expect(shelf.getByRole('heading', { name: /DC Comics.*1980s/ })).toBeVisible()
      await expect(shelf.getByTestId('library-editorial-shelf-item')).toHaveCount(2)
      const shelfIds = await shelf
        .getByTestId('library-editorial-shelf-item')
        .evaluateAll((rows) => rows.map((row) => row.getAttribute('data-issue-id')))
      expect(shelfIds).toEqual(['10', '11'])

      // Exact issue titles and the existing thread links, not a new route.
      await expect(shelf.getByRole('link', { name: /Swamp Thing #21/ })).toHaveAttribute(
        'href',
        '/thread/20',
      )
      await expect(shelf.getByRole('link', { name: /Hellblazer #8/ })).toHaveAttribute(
        'href',
        '/thread/111',
      )
      await expect(shelf.getByText(/Marvel|1990s|Unknown Date|No Owned Cover/)).toHaveCount(0)

      // Ordinary results still contain every owned row, including the
      // unknown-date issue, so nothing moved out of search.
      await expect(page.getByTestId('library-search-result')).toHaveCount(6)
      await expect(page.getByRole('link', { name: 'Unknown Date #1' })).toBeVisible()

      // Real proportional covers: the shared frame keeps a 2:3 box.
      const cover = shelf.getByTestId('comic-issue-cover').first()
      const coverBox = await cover.boundingBox()
      expect(coverBox).not.toBeNull()
      expect(coverBox!.height / coverBox!.width).toBeCloseTo(1.5, 1)

      // The shelf link is reachable through the real Tab order and paints the
      // shared focus ring, not just DOM focus.
      const shelfLink = shelf.getByTestId('library-editorial-shelf-link').first()
      await page.getByTestId('library-search-input').focus()
      let shelfLinkFocused = false
      for (let press = 0; press < 24; press += 1) {
        await page.keyboard.press('Tab')
        shelfLinkFocused = await shelfLink.evaluate(
          (element) => element === document.activeElement,
        )
        if (shelfLinkFocused) break
      }
      expect(shelfLinkFocused).toBe(true)
      expect(await shelfLink.evaluate((element) => getComputedStyle(element).boxShadow)).not.toBe(
        'none',
      )

      // No horizontal overflow and no shelf control outside the viewport.
      const overflow = await readOverflow(page)
      expect(overflow.clientWidth).toBe(testCase.width)
      expect(overflow.scrollWidth).toBeLessThanOrEqual(overflow.clientWidth + 1)
      for (const link of await shelf.getByTestId('library-editorial-shelf-link').all()) {
        const box = await link.boundingBox()
        expect(box).not.toBeNull()
        expect(box!.x).toBeGreaterThanOrEqual(0)
        expect(box!.x + box!.width).toBeLessThanOrEqual(testCase.width + 1)
      }

      // One bounded page feeds both the list and the shelf: no request, token
      // or automatic paging exists solely for the shelf.
      const matchRequests = libraryRequests.filter((url) =>
        url.pathname.endsWith('/issueMatches'),
      )
      expect(matchRequests).toHaveLength(1)
      expect(matchRequests[0].searchParams.get('page_token')).toBeNull()

      // Browsing and the shelf leave Roll and reading state untouched.
      expect(
        await page.evaluate(() =>
          sessionStorage.getItem('comicpile:roll-pending-selection:e2e'),
        ),
      ).toBe('{"threadId":99}')
      expect(
        await page.evaluate(() => localStorage.getItem('comic_pile_last_session_id_e2e')),
      ).toBe('99')
      expect(writes).toEqual([])
      // Rendering and browsing the shelf never reset the resolved theme, and no
      // appearance override was written behind the reader's back.
      expect(await readTheme()).toEqual(expectedTheme)
      expect(await page.evaluate((key) => localStorage.getItem(key), APPEARANCE_KEY)).toBeNull()
    })
  }

  test('desktop: shelf links navigate like ordinary issue rows', async ({
    authenticatedPage: page,
    allowExpectedBrowserFailures,
  }) => {
    allowSessionlessRollBootstrap(allowExpectedBrowserFailures)
    await page.setViewportSize(DESKTOP_VIEWPORT)
    const thread = await createThread(page, {
      title: 'Swamp Thing',
      issues_remaining: 1,
      total_issues: 1,
    })
    await installLibraryRoutes(page, thread.id)
    await openQueueWithPanel(page)

    const shelfLink = page.getByTestId('library-editorial-shelf-link').first()
    await expect(shelfLink).toBeVisible()
    await shelfLink.focus()
    await page.keyboard.press('Enter')
    await page.waitForURL(`**/thread/${thread.id}`)
    await page.goBack({ waitUntil: 'domcontentloaded' })
    await expect(page.getByTestId('library-editorial-shelf')).toBeVisible()
  })
})
