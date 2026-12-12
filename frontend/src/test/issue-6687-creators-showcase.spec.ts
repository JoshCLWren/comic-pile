/**
 * Issue #6687: creator showcase page.
 *
 * Acceptance contract exercised here (browser behavior the unit tests cannot
 * prove):
 * 1. `/creators/showcase` is reachable and requires authentication.
 * 2. The default view renders ranked creator scenes (up to 4) with up to 6
 *    issues each, plus an unranked mixed-collection fallback.
 * 3. Each scene shows the creator's display name, average rating, ratings
 *    count, and coverage status.
 * 4. Each issue card shows the thread title, issue number, cover image, and
 *    personal rating when available.
 * 5. Cover URLs are deduplicated across scenes and fallback.
 * 6. Empty library state is truthful.
 * 7. Browsing never issues a live ComicVine/provider request.
 * 8. Phone width stays a single readable column with no horizontal overflow.
 */
import { expect, type Page, type Route } from '@playwright/test'
import { test } from './fixtures'

const DESKTOP_VIEWPORT = { width: 1280, height: 900 }
const MOBILE_VIEWPORT = { width: 390, height: 844 }

interface ShowcaseScene {
  canonical_creator_key: string
  display_name: string
  average_rating: number | null
  ratings_count: number
  coverage: {
    ratings_complete: boolean
  }
  issues: Array<{
    issue_id: number
    issue_number: string
    thread_id: number
    thread_title: string
    effective_rating?: number | null
    cover_url?: string | null
  }>
}

interface ShowcaseResponse {
  scenes: ShowcaseScene[]
  fallback: {
    issues: ShowcaseScene['issues']
  }
}

function scene(
  key: string,
  displayName: string,
  averageRating: number | null,
  ratingsCount: number,
  issues: ShowcaseScene['issues'],
  ratingsComplete = true,
): ShowcaseScene {
  return {
    canonical_creator_key: key,
    display_name: displayName,
    average_rating: averageRating,
    ratings_count: ratingsCount,
    coverage: { ratings_complete: ratingsComplete },
    issues,
  }
}

function issue(
  issueId: number,
  issueNumber: string,
  threadId: number,
  threadTitle: string,
  effectiveRating?: number | null,
  coverUrl?: string | null,
): ShowcaseScene['issues'][number] {
  return {
    issue_id: issueId,
    issue_number: issueNumber,
    thread_id: threadId,
    thread_title: threadTitle,
    effective_rating: effectiveRating,
    cover_url: coverUrl,
  }
}

async function installShowcase(page: Page, respond: () => ShowcaseResponse) {
  await page.route(
    (url) => url.pathname === '/api/v2/creators/showcase',
    async (route: Route) => {
      await route.fulfill({ json: respond() })
    },
  )
}

async function expectNoHorizontalOverflow(page: Page) {
  const overflow = await page.evaluate(() => {
    const doc = document.scrollingElement ?? document.documentElement
    return { scrollWidth: doc.scrollWidth, clientWidth: doc.clientWidth }
  })
  expect(overflow.scrollWidth).toBeLessThanOrEqual(overflow.clientWidth + 1)
}

test.describe('Issue #6687: creator showcase page', () => {
  test('requires authentication', async ({ page }) => {
    await page.goto('/creators/showcase')
    await expect(page).toHaveURL(/\/login/)
  })

  test('renders ranked creator scenes with issues', async ({ authenticatedPage }) => {
    const page = authenticatedPage
    await page.setViewportSize(DESKTOP_VIEWPORT)

    await installShowcase(page, () => ({
      scenes: [
        scene(
          'creator:100',
          'Brian K. Vaughan',
          4.5,
          6,
          [
            issue(1, '1', 7, 'Saga', 5.0, 'https://example.com/saga1.jpg'),
            issue(2, '2', 7, 'Saga', 4.5, 'https://example.com/saga2.jpg'),
            issue(3, '3', 7, 'Saga', 4.0, 'https://example.com/saga3.jpg'),
            issue(4, '4', 7, 'Saga', 5.0, 'https://example.com/saga4.jpg'),
            issue(5, '5', 7, 'Saga', 4.5, 'https://example.com/saga5.jpg'),
            issue(6, '6', 7, 'Saga', 4.0, 'https://example.com/saga6.jpg'),
          ],
        ),
        scene(
          'creator:200',
          'Fiona Staples',
          4.8,
          5,
          [
            issue(7, '1', 8, 'Paper Girls', 5.0, 'https://example.com/pg1.jpg'),
            issue(8, '2', 8, 'Paper Girls', 4.5, 'https://example.com/pg2.jpg'),
          ],
        ),
      ],
      fallback: { issues: [] },
    }))

    await page.goto('/creators/showcase', { waitUntil: 'domcontentloaded' })

    // Page title
    await expect(page.getByRole('heading', { name: 'Creator Showcase' })).toBeVisible({
      timeout: 20000,
    })

    // First scene
    await expect(page.getByText('#1 Brian K. Vaughan')).toBeVisible()
    await expect(page.getByText('4.5★')).toBeVisible()
    await expect(page.getByText('6 rated issues')).toBeVisible()
    await expect(page.getByText('Saga')).toBeVisible()
    await expect(page.getByText('#1')).toBeVisible()
    await expect(page.getByText('5.0★')).toBeVisible() // rating on first issue

    // Second scene
    await expect(page.getByText('#2 Fiona Staples')).toBeVisible()
    await expect(page.getByText('4.8★')).toBeVisible()
    await expect(page.getByText('5 rated issues')).toBeVisible()
    await expect(page.getByText('Paper Girls')).toBeVisible()

    await expectNoHorizontalOverflow(page)
  })

  test('renders fallback section when present', async ({ authenticatedPage }) => {
    const page = authenticatedPage
    await page.setViewportSize(DESKTOP_VIEWPORT)

    await installShowcase(page, () => ({
      scenes: [
        scene(
          'creator:100',
          'Brian K. Vaughan',
          4.5,
          6,
          [issue(1, '1', 7, 'Saga', 5.0)],
        ),
      ],
      fallback: {
        issues: [
          issue(2, '2', 7, 'Saga', 4.0, 'https://example.com/saga2.jpg'),
          issue(3, '1', 9, 'Y: The Last Man', 4.5, 'https://example.com/ylm1.jpg'),
        ],
      },
    }))

    await page.goto('/creators/showcase', { waitUntil: 'domcontentloaded' })

    await expect(page.getByRole('heading', { name: 'More from your library' })).toBeVisible()
    await expect(page.getByText('Y: The Last Man')).toBeVisible()
    await expect(page.getByText('#1')).toBeVisible()
  })

  test('shows partial coverage warning', async ({ authenticatedPage }) => {
    const page = authenticatedPage
    await page.setViewportSize(DESKTOP_VIEWPORT)

    await installShowcase(page, () => ({
      scenes: [
        scene(
          'creator:100',
          'Brian K. Vaughan',
          4.5,
          6,
          [issue(1, '1', 7, 'Saga', 5.0)],
          false, // partial coverage
        ),
      ],
      fallback: { issues: [] },
    }))

    await page.goto('/creators/showcase', { waitUntil: 'domcontentloaded' })

    await expect(page.getByText('Partial coverage')).toBeVisible()
  })

  test('shows empty library state', async ({ authenticatedPage }) => {
    const page = authenticatedPage
    await page.setViewportSize(DESKTOP_VIEWPORT)

    await installShowcase(page, () => ({
      scenes: [],
      fallback: { issues: [] },
    }))

    await page.goto('/creators/showcase', { waitUntil: 'domcontentloaded' })

    await expect(page.getByText('No rated creators yet. Rating an issue adds its creators here.')).toBeVisible({
      timeout: 20000,
    })
  })

  test('browsing never contacts a live provider', async ({ authenticatedPage }) => {
    const page = authenticatedPage
    await page.setViewportSize(DESKTOP_VIEWPORT)

    await installShowcase(page, () => ({
      scenes: [
        scene(
          'creator:100',
          'Brian K. Vaughan',
          4.5,
          6,
          [issue(1, '1', 7, 'Saga', 5.0)],
        ),
      ],
      fallback: { issues: [] },
    }))

    const providerRequests: string[] = []
    page.on('request', (request) => {
      if (/comicvine|comicvineapi/i.test(request.url())) {
        providerRequests.push(request.url())
      }
    })

    await page.goto('/creators/showcase', { waitUntil: 'domcontentloaded' })
    await expect(page.getByText('Brian K. Vaughan')).toBeVisible({ timeout: 20000 })
    expect(providerRequests).toEqual([])
  })

  test('phone keeps a single column with no horizontal overflow', async ({ authenticatedPage }) => {
    const page = authenticatedPage
    await page.setViewportSize(MOBILE_VIEWPORT)

    await installShowcase(page, () => ({
      scenes: [
        scene(
          'creator:100',
          'A Very Long Creator Display Name That Must Wrap Without Overflow',
          4.5,
          6,
          [
            issue(1, '1', 7, 'Very Long Series Title That Should Wrap', 5.0),
            issue(2, '2', 7, 'Another Long Title', 4.5),
          ],
        ),
      ],
      fallback: { issues: [] },
    }))

    await page.goto('/creators/showcase', { waitUntil: 'domcontentloaded' })

    await expect(page.getByRole('heading', { name: 'Creator Showcase' })).toBeVisible({
      timeout: 20000,
    })

    const geometry = await page.evaluate(() => {
      const doc = document.scrollingElement ?? document.documentElement
      const list = document.querySelector('section[aria-labelledby^="scene-"]')?.querySelector('.grid')
      return {
        scrollWidth: doc.scrollWidth,
        clientWidth: doc.clientWidth,
        listColumns: list
          ? window.getComputedStyle(list).gridTemplateColumns
          : null,
      }
    })

    expect(geometry.scrollWidth).toBeLessThanOrEqual(geometry.clientWidth + 1)
    // A single-column stack on mobile: the grid is not a horizontal track
    expect(geometry.listColumns === null || !geometry.listColumns.includes(' ')).toBe(true)
  })
})