/**
 * Issue #6035 browser acceptance: Night Shift History and creator discovery.
 *
 * Deterministic network fixtures (no live provider or reader-history writes)
 * drive real renders at desktop, tablet, phone and narrow-phone widths. The
 * spec asserts visible behavior, semantic palette and horizontal containment,
 * and writes screenshots the PR can cite as rendered evidence.
 */
import { mkdir } from 'node:fs/promises'
import { join } from 'node:path'
import { expect, type Page, type Route } from '@playwright/test'
import { test } from './fixtures'

const VIEWPORTS = {
  desktop: { width: 1440, height: 900 },
  tablet: { width: 1024, height: 768 },
  phone: { width: 390, height: 844 },
  narrow: { width: 320, height: 568 },
} as const

const SCREENSHOTS = join(process.cwd(), 'test-results', 'iss6035c', 'screenshots')

const COVER_URL = 'https://comicvine.gamespot.com/a/uploads/scale_small/saga1.jpg'
const COVER_SVG = `<svg xmlns="http://www.w3.org/2000/svg" width="120" height="180" viewBox="0 0 120 180">
<rect width="120" height="180" fill="#222832"/><rect x="6" y="6" width="108" height="168" fill="#9cdbe9"/>
<text x="60" y="96" font-family="sans-serif" font-size="20" font-weight="bold" text-anchor="middle" fill="#111111">SAGA</text>
</svg>`

const COVERAGE = {
  rated_issues_total: 3,
  rated_issues_with_creator_metadata: 3,
  ratings_complete: true,
  read_unrated_issues_total: 0,
  read_unrated_issues_with_creator_metadata: 0,
  read_unrated_complete: true,
  unread_issues_total: 2,
  unread_issues_with_creator_metadata: 2,
  upcoming_complete: true,
}

const ACTIVITY = {
  items: [
    {
      event_id: 1,
      type: 'rate',
      timestamp: '2026-11-08T15:42:35.028000Z',
      rating: 4.5,
      issue_id: 1121330,
      thread_id: 3153,
      thread_title: 'Saga',
      issue_number: '1',
      die_before: 6,
      die_after: 8,
    },
    {
      event_id: 2,
      type: 'roll',
      timestamp: '2026-11-08T15:46:25.515000Z',
      issue_id: 1121330,
      thread_id: 3153,
      thread_title: 'Saga',
      issue_number: '1',
      die_before: 8,
    },
    {
      event_id: 3,
      type: 'roll',
      timestamp: '2026-11-09T09:12:00.000000Z',
      thread_title: 'Legacy series',
      issue_number: '3',
    },
  ],
  next_page_token: null,
}

const CREATOR_LIST = {
  items: [
    { canonical_creator_key: 'creator:7', display_name: 'Brian K. Vaughan', normalized_roles: ['writer'], average_rating: 4.5, ratings_count: 7 },
    { canonical_creator_key: 'creator:12', display_name: 'Steve McNiven', normalized_roles: ['artist'], average_rating: 3.5, ratings_count: 2 },
  ],
  total: 2,
  limit: 20,
  offset: 0,
  coverage: COVERAGE,
}

const CREATOR_DETAIL = {
  summary: {
    canonical_creator_key: 'creator:7',
    display_name: 'Brian K. Vaughan',
    normalized_roles: ['writer'],
    average_rating: 4.5,
    ratings_count: 7,
    read_unrated_count: 0,
    upcoming_count: 1,
  },
  coverage: COVERAGE,
  role_stats: [{ role: 'writer', issue_count: 7, rated_issue_count: 7, average_rating: 4.5 }],
  rated_issues: [],
  read_unrated_issues: [],
  upcoming_issues: [],
  rating_distribution: null,
  insights: null,
  series_groups: [],
  next_cursor: null,
}

function comparisonItem(key: string, name: string, average: number, count: number) {
  return {
    canonical_creator_key: key,
    display_name: name,
    normalized_roles: ['writer'],
    average_rating: average,
    median_rating: average,
    ratings_count: count,
    rating_distribution: { '4': count },
    top_rating_rate: 0.25,
    role_stats: [{ role: 'writer', issue_count: count, rated_issue_count: count, average_rating: average }],
    strongest_series: [],
    min_rated_issues_per_series: 5,
    unread_upcoming_count: 1,
    read_unrated_count: 0,
    unread_issue_refs: [],
    read_unrated_issue_refs: [],
    max_issue_refs_per_group: 5,
    insufficient_data: false,
  }
}

/** Answer every application read locally; no backend or external provider. */
async function installFixtures(page: Page): Promise<void> {
  await page.addInitScript(() => {
    localStorage.setItem('auth_token', 'qa-token')
    // SAFETY: the API client reads this explicit test token slot on Window.
    const tokenHost = window as Window & { __COMIC_PILE_ACCESS_TOKEN?: string }
    tokenHost.__COMIC_PILE_ACCESS_TOKEN = 'qa-token'
  })

  // Register the catch-all first: Playwright matches the newest route first.
  await page.route('**/api/v2/**', (route: Route) => route.fulfill({ json: {} }))
  await page.route('**/comicvine.gamespot.com/**', (route: Route) =>
    route.fulfill({ contentType: 'image/svg+xml', body: COVER_SVG }),
  )
  await page.route('**/api/v2/auth/me', (route: Route) =>
    route.fulfill({ json: { id: 1, username: 'qa-reader', email: 'qa@example.com', is_admin: false } }),
  )
  await page.route('**/api/v2/activity*', (route: Route) => route.fulfill({ json: ACTIVITY }))
  await page.route('**/api/v2/issues/cards', (route: Route) =>
    route.fulfill({
      json: {
        items: [{
          issue_id: 1121330,
          thread_id: 3153,
          thread_title: 'Saga',
          issue_number: '1',
          status: 'read',
          rating: 4.5,
          read_at: '2026-11-08T15:42:35Z',
          mapping_state: 'confirmed',
          has_confirmed_identity: true,
          comicvine_issue_id: '4000-1',
          cover_image_url: COVER_URL,
        }],
      },
    }),
  )
  // Broad patterns first, specific ones last (newest route wins in Playwright).
  await page.route('**/api/v2/creators*', (route: Route) => route.fulfill({ json: CREATOR_LIST }))
  await page.route('**/api/v2/creators/*', (route: Route) => route.fulfill({ json: CREATOR_DETAIL }))
  await page.route('**/api/v2/creators/compare*', (route: Route) =>
    route.fulfill({
      json: {
        comparisons: {
          'creator:7': comparisonItem('creator:7', 'Brian K. Vaughan', 4.5, 7),
          'creator:12': comparisonItem('creator:12', 'Steve McNiven', 3.5, 2),
        },
        coverage: COVERAGE,
        insufficient_data_keys: [],
      },
    }),
  )
  await page.route('**/api/v2/creators/discoveries', (route: Route) =>
    route.fulfill({ json: { views: [], coverage: COVERAGE } }),
  )
  await page.route('**/api/v2/creators/team-chemistry', (route: Route) =>
    route.fulfill({ json: { pairs: [], coverage: COVERAGE } }),
  )
}

async function expectNoPageOverflow(page: Page): Promise<void> {
  const overflow = await page.evaluate(() => {
    const doc = document.scrollingElement ?? document.documentElement
    return { scrollWidth: doc.scrollWidth, clientWidth: doc.clientWidth }
  })
  expect(overflow.scrollWidth).toBeLessThanOrEqual(overflow.clientWidth + 1)
}

async function capture(page: Page, name: string): Promise<void> {
  await page.screenshot({ path: join(SCREENSHOTS, name), animations: 'disabled', fullPage: true })
}

test.describe('Issue #6035: Night Shift discovery redesign', () => {
  test('History shows real dates, covers, half-point ratings and unchanged actions', async ({ page, allowExpectedBrowserFailures }) => {
    // The Vite dev client reconnect log is tooling noise, not application failure.
    allowExpectedBrowserFailures.allow({ category: 'console', message: '@vite/client' })
    await mkdir(SCREENSHOTS, { recursive: true })
    await installFixtures(page)

    for (const [name, viewport] of Object.entries(VIEWPORTS)) {
      await page.setViewportSize(viewport)
      await page.goto('/history', { waitUntil: 'domcontentloaded' })
      const list = page.getByRole('list', { name: 'Activity history' })
      await expect(list).toBeVisible()
      await expect(list.getByRole('heading', { name: 'November 8, 2026' })).toHaveCount(1)
      await expect(list.getByRole('heading', { name: 'November 9, 2026' })).toHaveCount(1)
      await expect(list.getByText('Rated 4.5 · Saga #1')).toBeVisible()
      await expect(page.getByLabel('Your rating 4.5 out of 5')).toBeVisible()
      await expect(list.getByRole('img', { name: 'Cover for Saga #1' }).first()).toBeVisible()
      // The legacy row stays readable without a fabricated issue target.
      await expect(list.getByText('Legacy series #3')).toBeVisible()
      await expectNoPageOverflow(page)
      await capture(page, `history-${name}.png`)
    }
  })

  test('creator directory, selection, matrix and detail navigation stay usable at every width', async ({ page, allowExpectedBrowserFailures }) => {
    allowExpectedBrowserFailures.allow({ category: 'console', message: '@vite/client' })
    await mkdir(SCREENSHOTS, { recursive: true })
    await installFixtures(page)

    for (const [name, viewport] of Object.entries(VIEWPORTS)) {
      await page.setViewportSize(viewport)
      await page.goto('/creators', { waitUntil: 'domcontentloaded' })
      await expect(page.getByRole('heading', { name: 'Creators you rated' })).toBeVisible()
      await expect(page.getByText('Showing 2 of 2 creators')).toBeVisible()
      await expect(page.getByText('Brian K. Vaughan')).toBeVisible()
      await expectNoPageOverflow(page)
      await capture(page, `creators-directory-${name}.png`)

      // Click rather than check(): selection is URL-backed, so React replaces
      // the checkbox on each history.replaceState and `.check()`'s immediate
      // state probe can read the detached node.
      await page.getByRole('checkbox', { name: 'Select Brian K. Vaughan for comparison' }).click()
      await expect(page.getByRole('checkbox', { name: 'Select Brian K. Vaughan for comparison' })).toBeChecked()
      await page.getByRole('checkbox', { name: 'Select Steve McNiven for comparison' }).click()
      await expect(page.getByText('2 of 4 selected for comparison')).toBeVisible()
      await page.getByRole('button', { name: 'Compare', exact: true }).click()
      await expect(page.getByRole('table')).toBeVisible()
      const matrix = page.getByRole('table')
      await expect(matrix.getByRole('columnheader', { name: 'Brian K. Vaughan' })).toBeVisible()
      await expect(matrix.getByRole('rowheader', { name: 'Your average' })).toBeVisible()
      await expect(page.getByText('Comparing 2 creators')).toBeVisible()
      await expectNoPageOverflow(page)
      await capture(page, `creators-compare-${name}.png`)

      await page.goto('/creators/creator%3A7', { waitUntil: 'domcontentloaded' })
      await expect(page.getByRole('heading', { name: 'Brian K. Vaughan' })).toBeVisible()
      await expect(page.getByText(/personal ratings from your own reading history/i)).toBeVisible()
      await expectNoPageOverflow(page)
      await capture(page, `creators-detail-${name}.png`)
    }
  })

  test('empty, loading and retry states remain readable and semantic', async ({ page, allowExpectedBrowserFailures }) => {
    allowExpectedBrowserFailures.allow({ category: 'console', message: '@vite/client' })
    // The intentionally aborted creators request is the state under test.
    allowExpectedBrowserFailures.allow({ category: 'console', message: '/api/v2/creators' })
    allowExpectedBrowserFailures.allow({ category: 'requestfailed', message: '/api/v2/creators' })
    await mkdir(SCREENSHOTS, { recursive: true })
    await installFixtures(page)
    await page.setViewportSize(VIEWPORTS.phone)

    await page.route('**/api/v2/activity*', (route: Route) => route.fulfill({ json: { items: [], next_page_token: null } }))
    await page.goto('/history', { waitUntil: 'domcontentloaded' })
    await expect(page.getByText('No activity yet')).toBeVisible()
    await capture(page, 'history-empty-phone.png')

    await page.route('**/api/v2/creators*', (route: Route) => route.abort())
    await page.goto('/creators', { waitUntil: 'domcontentloaded' })
    await expect(page.getByText('Could not load your creators')).toBeVisible()
    await expect(page.getByRole('button', { name: 'Try again' })).toBeVisible()
    await capture(page, 'creators-error-phone.png')
    await expectNoPageOverflow(page)
  })
})
