/**
 * Issue #3575: History must search/filter the reader's chronological activity
 * on the server (text, series, activity type and reader-local dates), expose a
 * clear/reset action, and tell the truth when a filtered page has no rows.
 *
 * The activity resource is stubbed at the network edge so the assertions
 * observe the exact query parameters the real History page sends and the exact
 * order of the rows it renders. Auth still uses a genuinely registered user.
 */
import { expect, type APIRequestContext, type Page } from '@playwright/test'
import { test } from './auth-fixtures'
import { generateTestUser } from './helpers'

const ACTIVITY_PATH = '/api/v2/activity'

type ActivityRow = {
  event_id: number
  type: string
  timestamp: string
  die_before: number | null
  die_after: number | null
  rating: number | null
  issue_id: number | null
  thread_id: number | null
  thread_title: string | null
  issue_number: string | null
  session_id: number | null
}

const rolled: ActivityRow = {
  event_id: 1050511,
  type: 'roll',
  timestamp: '2026-11-08T15:42:35.028000Z',
  die_before: 6,
  die_after: null,
  rating: null,
  issue_id: 1121330,
  thread_id: 3153,
  thread_title: 'Saga',
  issue_number: '4',
  session_id: null,
}

const rated: ActivityRow = {
  event_id: 1050517,
  type: 'rate',
  timestamp: '2026-11-08T16:01:54.388000Z',
  die_before: 10,
  die_after: 8,
  rating: 4.5,
  issue_id: 52329,
  thread_id: 8417,
  thread_title: 'Astro City: Astra',
  issue_number: '2',
  session_id: null,
}

function activityBody(items: ActivityRow[], nextPageToken: string | null = null) {
  return JSON.stringify({
    activities: items,
    events: items,
    items,
    next_page_token: nextPageToken,
    next_cursor: nextPageToken,
  })
}

/** Stub rows that actually honor the filters, so row assertions can fail. */
function matchingRows(url: URL): ActivityRow[] {
  const params = url.searchParams
  const type = params.get('type')
  const series = params.get('series')?.trim().toLowerCase()
  const q = params.get('q')?.trim().toLowerCase()
  const from = params.get('date_from')
  const to = params.get('date_to')
  return [rolled, rated].filter((row) => {
    if (type && row.type !== type) return false
    if (series && !(row.thread_title ?? '').toLowerCase().includes(series)) return false
    if (q) {
      const haystack = [row.thread_title, row.issue_number, row.type]
        .filter(Boolean)
        .join(' ')
        .toLowerCase()
      if (!haystack.includes(q)) return false
    }
    if (from && row.timestamp.slice(0, 10) < from) return false
    if (to && row.timestamp.slice(0, 10) > to) return false
    return true
  })
}

async function registerRealUser(page: Page, request: APIRequestContext): Promise<void> {
  const user = generateTestUser()
  const registered = await request.post('/api/v2/auth/register', {
    data: { username: user.username, email: user.email, password: user.password },
  })
  expect(registered.ok(), `register failed: ${registered.status()}`).toBeTruthy()
  const loggedIn = await request.post('/api/v2/auth/login', {
    data: { username: user.username, password: user.password },
  })
  expect(loggedIn.ok(), `login failed: ${loggedIn.status()}`).toBeTruthy()
  // SAFETY: this test reads only the access_token field of the asserted login response.
  const body = (await loggedIn.json()) as { access_token?: string }
  expect(body.access_token, 'login response must carry an access token').toBeTruthy()
  await page.addInitScript((accessToken: string) => {
    localStorage.setItem('auth_token', accessToken)
    // SAFETY: this test sets and reads this exact global token slot on the injected page.
    const clientWindow = window as Window & { __COMIC_PILE_ACCESS_TOKEN?: string }
    clientWindow.__COMIC_PILE_ACCESS_TOKEN = accessToken
  }, body.access_token!)
}

test.describe('History search and filters (issue #3575)', () => {
  test('combined filters reach the activity resource and chronology is preserved', async ({
    page,
    request,
  }) => {
    const requests: URL[] = []
    await page.route(
      (url) => url.pathname === ACTIVITY_PATH,
      async (route) => {
        const url = new URL(route.request().url())
        requests.push(url)
        await route.fulfill({
          status: 200,
          contentType: 'application/json',
          body: activityBody(matchingRows(url)),
        })
      },
    )
    await registerRealUser(page, request)
    await page.goto('/history')

    const list = page.getByRole('list', { name: 'Activity history' })
    await expect(list.getByRole('listitem')).toHaveCount(2)
    await expect(list.getByRole('listitem').first()).toContainText('Rolled · Saga #4')

    await page.getByRole('searchbox', { name: 'Search activity' }).fill('Saga')
    await page.getByRole('searchbox', { name: 'Series' }).fill('Saga')
    await page.getByRole('combobox', { name: 'Activity type' }).selectOption('roll')
    await page.getByLabel('From date').fill('2026-11-08')
    await page.getByLabel('To date').fill('2026-11-09')

    // Text inputs settle through a short debounce; wait for the final request
    // that carries every control, not the intermediate keystroke requests.
    await expect
      .poll(() => {
        const params = requests.at(-1)?.searchParams
        if (!params) return ''
        return [
          params.get('q'),
          params.get('series'),
          params.get('type'),
          params.get('date_from'),
          params.get('date_to'),
        ].join('|')
      })
      .toBe('Saga|Saga|roll|2026-11-08|2026-11-09')
    const latest = requests.at(-1)!
    expect(latest.searchParams.get('series')).toBe('Saga')
    expect(latest.searchParams.get('type')).toBe('roll')
    expect(latest.searchParams.get('date_from')).toBe('2026-11-08')
    expect(latest.searchParams.get('date_to')).toBe('2026-11-09')
    expect(latest.searchParams.get('timezone')).toBeTruthy()
    expect(latest.searchParams.get('limit')).toBe('50')

    // The stub now honors the filters: only the rolled Saga row survives, and
    // its chronology is unchanged.
    await expect(list.getByRole('listitem')).toHaveCount(1)
    await expect(list.getByRole('listitem').first()).toContainText('Rolled · Saga #4')

    await page.getByRole('button', { name: 'Clear filters' }).click()
    await expect(page.getByRole('combobox', { name: 'Activity type' })).toHaveValue('')
    await expect(page.getByRole('searchbox', { name: 'Search activity' })).toHaveValue('')
    await expect(page.getByRole('searchbox', { name: 'Series' })).toHaveValue('')
    await expect(page.getByRole('button', { name: 'Clear filters' })).toBeDisabled()
    await expect(list.getByRole('listitem')).toHaveCount(2)
  })

  test('the newest action leads the first page and older pages append below', async ({
    page,
    request,
  }) => {
    // The resource pages `timestamp DESC, id DESC`: rated is newer than rolled.
    const oldest: ActivityRow = {
      ...rolled,
      event_id: 1050510,
      timestamp: '2026-10-01T12:00:00.000000Z',
      issue_number: '1',
    }
    const requests: URL[] = []
    await page.route(
      (url) => url.pathname === ACTIVITY_PATH,
      async (route) => {
        const url = new URL(route.request().url())
        requests.push(url)
        const token = url.searchParams.get('page_token')
        await route.fulfill({
          status: 200,
          contentType: 'application/json',
          body: token
            ? activityBody([oldest])
            : activityBody([rated, rolled], 'older-page'),
        })
      },
    )
    await registerRealUser(page, request)
    await page.goto('/history')

    const list = page.getByRole('list', { name: 'Activity history' })
    await expect(list.getByRole('listitem')).toHaveCount(2)
    await expect(list.getByRole('listitem').first()).toContainText(
      'Rated 4.5 · Astro City: Astra #2',
    )

    await page.getByRole('button', { name: 'Load more activity' }).click()
    await expect(list.getByRole('listitem')).toHaveCount(3)
    await expect(list.getByRole('listitem').last()).toContainText('Rolled · Saga #1')
    expect(requests.at(-1)?.searchParams.get('page_token')).toBe('older-page')
  })

  test('a filtered empty result is distinct from an empty history', async ({ page, request }) => {
    await page.route(
      (url) => url.pathname === ACTIVITY_PATH,
      async (route) => {
        await route.fulfill({
          status: 200,
          contentType: 'application/json',
          body: activityBody([]),
        })
      },
    )
    await registerRealUser(page, request)
    await page.goto('/history')

    await expect(page.locator('div[role="status"]', { hasText: 'No activity yet' })).toBeVisible()
    await page.getByRole('combobox', { name: 'Activity type' }).selectOption('reset_dice')

    await expect(page.locator('div[role="status"]', { hasText: 'No activity matches these filters' })).toBeVisible()
    await expect(page.locator('div[role="status"]', { hasText: 'No activity yet' })).toHaveCount(0)
    await expect(page.getByRole('button', { name: 'Clear filters' })).toBeEnabled()

    await page.getByRole('button', { name: 'Clear filters' }).click()
    await expect(page.locator('div[role="status"]', { hasText: 'No activity yet' })).toBeVisible()
  })

  test('an inverted date range is blocked before it reaches the server', async ({
    page,
    request,
  }) => {
    const requests: URL[] = []
    await page.route(
      (url) => url.pathname === ACTIVITY_PATH,
      async (route) => {
        const url = new URL(route.request().url())
        requests.push(url)
        await route.fulfill({
          status: 200,
          contentType: 'application/json',
          body: activityBody(matchingRows(url)),
        })
      },
    )
    await registerRealUser(page, request)
    await page.goto('/history')

    const list = page.getByRole('list', { name: 'Activity history' })
    await expect(list.getByRole('listitem')).toHaveCount(2)

    // Set To first: the last valid range still matches both rows, so the
    // inverted draft must leave real rows on screen instead of a dead 400.
    await page.getByLabel('To date').fill('2026-11-09')
    await expect(list.getByRole('listitem')).toHaveCount(2)
    await page.getByLabel('From date').fill('2026-11-10')

    await expect(page.getByText('From date must not be after To date.')).toBeVisible()
    await expect(page.getByLabel('From date')).toHaveAttribute('aria-invalid', 'true')
    // The last valid filters remain applied, so the reader still sees rows.
    await expect(list.getByRole('listitem')).toHaveCount(2)
    const inverted = requests.filter((url) => {
      const from = url.searchParams.get('date_from')
      const to = url.searchParams.get('date_to')
      return !!from && !!to && from > to
    })
    expect(inverted).toEqual([])
  })
})
