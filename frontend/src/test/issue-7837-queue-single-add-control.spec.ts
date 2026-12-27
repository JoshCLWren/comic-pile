import { expect, type Page } from '@playwright/test'
import { test } from './fixtures'
import { getAuthToken } from './helpers'

/**
 * #7837: the Queue header had three competing add-ish buttons
 * ("Add from ComicVine", "Match Series", "Add Series"). It now has exactly one
 * add control per viewport (header button on md+, floating action on phones),
 * which always opens ComicVine search first; the typed form is its in-dialog
 * fallback and keeps the search text as the title. Matching, shuffle and
 * removed series moved into the shared More menu.
 */

const VIEWPORTS = [
  { width: 390, height: 844 },
  { width: 1440, height: 900 },
] as const

async function authHeaders(page: Page): Promise<Record<string, string>> {
  const token = await getAuthToken(page)
  expect(token).toBeTruthy()
  const csrf = await page.request.get('/api/v2/auth/csrf', {
    headers: token ? { Authorization: `Bearer ${token}` } : undefined,
  })
  expect(csrf.ok(), await csrf.text()).toBeTruthy()
  // SAFETY: the auth endpoint supplies the CSRF token for these fixture writes.
  const { csrf_token } = (await csrf.json()) as { csrf_token: string }
  return {
    Authorization: `Bearer ${token}`,
    'Content-Type': 'application/json',
    'X-CSRF-Token': csrf_token,
  }
}

async function firstQueueThread(page: Page): Promise<{ id: number; title: string }> {
  const token = await getAuthToken(page)
  const response = await page.request.get('/api/v2/threads', {
    headers: token ? { Authorization: `Bearer ${token}` } : undefined,
  })
  expect(response.ok(), await response.text()).toBeTruthy()
  // SAFETY: the threads list payload contract used by the Queue fixture.
  const payload = (await response.json()) as { threads: Array<{ id: number; title: string }> }
  expect(payload.threads.length).toBeGreaterThan(0)
  return payload.threads[0]!
}

for (const viewport of VIEWPORTS) {
  test(`Queue has exactly one add control and one add flow at ${viewport.width}px`, async ({
    authenticatedWithThreadsPage: page,
  }, testInfo) => {
    await page.setViewportSize({ width: viewport.width, height: viewport.height })
    const thread = await firstQueueThread(page)

    await page.route('**/api/v2/comicvine/search/series**', (route) => {
      const query = new URL(route.request().url()).searchParams.get('q') ?? ''
      const matched = query.toLowerCase().includes('stormwatch')
      return route.fulfill({
        json: {
          query,
          results: matched
            ? [
                {
                  comicvine_volume_id: 42,
                  name: 'Stormwatch',
                  publisher: 'WildStorm',
                  start_year: 1993,
                  issue_count: 12,
                  site_detail_url: null,
                  image_url: null,
                },
              ]
            : [],
          total_available: matched ? 1 : 0,
          offset: 0,
          limit: 10,
          has_more: false,
          next_offset: null,
        },
      })
    })
    await page.route('**/api/v2/comicvine/series/*/import-status', (route) =>
      route.fulfill({
        json: {
          comicvine_volume_id: 42,
          imported: false,
          thread_id: null,
          series_name: null,
          issue_count: null,
        },
      }),
    )
    await page.route('**/api/v2/comicvine/series:import', (route) =>
      route.fulfill({
        json: {
          thread_id: thread.id,
          series_name: 'Stormwatch',
          comicvine_volume_id: 42,
          total_issues_in_series: 12,
          issues_adopted: 0,
          issues_skipped: 0,
          issues_conflict: 0,
          issue_results: [],
          reading_order_id: null,
          position: null,
          total_items: null,
          thread_created: false,
        },
      }),
    )

    await page.goto('/queue')
    await expect(page.getByRole('heading', { name: 'My Comics', exact: true })).toBeVisible()

    // Exactly one control adds a series at this width, by accessible name.
    const addControls = page.getByRole('button', { name: /^add series$/i })
    await expect(addControls).toHaveCount(1)
    // The competing header entries are gone, not merely restyled. Row-level
    // mapping repair keeps its own "Match series" action outside the header.
    const header = page
      .locator('header')
      .filter({ has: page.getByRole('heading', { name: 'My Comics', exact: true }) })
    await expect(header.getByRole('button', { name: /add from comicvine/i })).toHaveCount(0)
    await expect(header.getByRole('button', { name: /^map series$/i })).toHaveCount(0)
    await expect(header.getByRole('button', { name: /^shuffle$/i })).toHaveCount(0)

    // The one flow starts at ComicVine search.
    await addControls.click()
    await expect(page.getByRole('heading', { name: 'Add Series from ComicVine' })).toBeVisible()
    await page.screenshot({ path: testInfo.outputPath(`queue-add-search-${viewport.width}.png`) })

    // A search match can be added from here.
    const search = page.getByPlaceholder('Search series title (e.g., Batman, Saga, One Piece)')
    await search.fill('Stormwatch')
    await search.press('Enter')
    await page
      .getByRole('button', { name: 'Stormwatch - WildStorm, 1993, 12 issues' })
      .click()
    await page.getByRole('button', { name: 'Add Series to ComicPile' }).click()
    await expect(page.getByTestId('toast-notification')).toBeVisible()
    await expect(page.getByRole('heading', { name: 'Add Series from ComicVine' })).toHaveCount(0)

    // The typed form is the in-dialog fallback when search has no match, and
    // it keeps the text already typed.
    await addControls.click()
    const fallbackSearch = page.getByPlaceholder(
      'Search series title (e.g., Batman, Saga, One Piece)',
    )
    await fallbackSearch.fill('No Such Series')
    await fallbackSearch.press('Enter')
    await expect(page.getByText('No series found. Try a different search term.')).toBeVisible()
    await page.getByRole('button', { name: "Can't find it? Type it in" }).click()
    await expect(page.getByLabel('Title', { exact: true })).toHaveValue('No Such Series')
    await page.screenshot({ path: testInfo.outputPath(`queue-type-in-${viewport.width}.png`) })
    await page.keyboard.press('Escape')
    await page.getByRole('button', { name: 'Discard changes' }).click()
  })

  test(`Queue maintenance actions stay reachable from the More menu by keyboard at ${viewport.width}px`, async ({
    authenticatedWithThreadsPage: page,
  }, testInfo) => {
    await page.setViewportSize({ width: viewport.width, height: viewport.height })
    const thread = await firstQueueThread(page)
    const headers = await authHeaders(page)
    const removed = await page.request.post('/api/v2/queue-exclusions', {
      headers,
      data: { thread_ids: [thread.id] },
    })
    expect(removed.ok(), await removed.text()).toBeTruthy()
    await page.route('**/api/v2/comicvine/search/series**', (route) =>
      route.fulfill({
        json: {
          query: thread.title,
          results: [],
          total_available: 0,
          offset: 0,
          limit: 10,
          has_more: false,
          next_offset: null,
        },
      }),
    )

    await page.goto('/queue')
    await expect(page.getByRole('heading', { name: 'My Comics', exact: true })).toBeVisible()

    const openMore = async () => {
      const more = page.getByTestId('queue-more-actions')
      await more.focus()
      await page.keyboard.press('Enter')
      await expect(page.getByRole('menu', { name: 'More' })).toBeVisible()
    }

    // Matching: the first item is focused on a keyboard open.
    await openMore()
    await expect(page.getByRole('menuitem', { name: 'Match series to ComicVine' })).toBeFocused()
    await page.keyboard.press('Enter')
    await expect(page.getByTestId('queue-map-series-dialog')).toBeVisible()
    await page.screenshot({ path: testInfo.outputPath(`queue-match-menu-${viewport.width}.png`) })
    await page.keyboard.press('Escape')
    await expect(page.getByTestId('queue-map-series-dialog')).toHaveCount(0)

    // Shuffle: one ArrowDown away, confirmed by the dialog it opens.
    await openMore()
    await page.keyboard.press('ArrowDown')
    await expect(page.getByRole('menuitem', { name: 'Shuffle' })).toBeFocused()
    await page.keyboard.press('Enter')
    await expect(page.getByRole('heading', { name: 'Shuffle My Comics' })).toBeVisible()
    await page.getByRole('button', { name: 'Cancel' }).click()

    // Removed: the last item opens the removed shelf in one keyboard pick.
    await openMore()
    await page.keyboard.press('End')
    await expect(page.getByRole('menuitem', { name: 'Removed (1)' })).toBeFocused()
    await page.keyboard.press('Enter')
    await expect(page.getByRole('button', { name: `Restore ${thread.title} to My Comics` })).toBeVisible()
  })
}
