/**
 * Issue #5694: authenticated Reader Stats must reflect a real completed read.
 *
 * This Chromium path registers a real reader through the shipped auth flow,
 * creates an owned series, commits a genuine Mark Read (not a roll, snooze,
 * rating-only edit or mocked API response), and then opens /reader-stats. The
 * owner-scoped aggregate response and the rendered calendar both prove the
 * action landed on the reader's local date exactly once.
 */
import { expect } from '@playwright/test'
import { test } from './fixtures'
import { createThread, gotoRollPage, getAuthToken } from './helpers'
import { chooseRollMoreAction } from './rollMoreActions'

const STATS_PATH = '/api/v2/readerStats'

test.describe('Reader Stats (#5694)', () => {
  test('a completed read appears in the authenticated reader calendar', async ({
    authenticatedPage,
  }) => {
    const page = authenticatedPage
    await page.setViewportSize({ width: 1280, height: 900 })
    const title = 'Reader Stats Series'
    await createThread(page, {
      title,
      issues_remaining: 2,
      total_issues: 2,
    })
    await gotoRollPage(page)

    await chooseRollMoreAction(page, 'Pick manually')
    const picker = page.getByRole('dialog', { name: 'Pick manually' })
    await picker.getByRole('combobox', { name: 'Series' }).fill(title)
    await picker.getByRole('option', { name: new RegExp(title) }).click()
    await picker.getByRole('button', { name: 'Open issue card' }).click()
    // A manual series choice opens the same candidate actions as a die face (#6085).
    await page
      .getByTestId('roll-candidate-actions-modal')
      .getByRole('button', { name: 'Read now' })
      .click()
    const card = page.getByTestId('direct-read-issue-panel')
    await expect(card).toBeVisible()

    const token = await getAuthToken(page)
    expect(token, 'authenticated fixture must carry an access token').toBeTruthy()
    const csrfResponse = await page.request.get('/api/v2/auth/csrf', {
      headers: { Authorization: `Bearer ${token}` },
    })
    expect(csrfResponse.ok()).toBeTruthy()
    // SAFETY: the authenticated CSRF bootstrap returns a JSON object with a csrf_token string.
    const csrfBody = (await csrfResponse.json()) as { csrf_token?: string }
    expect(csrfBody.csrf_token, 'CSRF bootstrap must return a token').toBeTruthy()
    const csrf = csrfBody.csrf_token!
    const before = await page.request.get(`${STATS_PATH}?days=30`, {
      headers: {
        Authorization: `Bearer ${token}`,
        Cookie: `csrf_token=${csrf}`,
      },
    })
    expect(before.ok()).toBeTruthy()
    // SAFETY: a successful readerStats response always carries total_reads and today_read fields.
    const beforeBody = (await before.json()) as { total_reads: number; today_read: boolean }
    const initialReads = beforeBody.total_reads

    // The panel opens the rating form only after its own Read now.
    await card.getByRole('button', { name: 'Read now', exact: true }).click()
    await card.getByRole('slider').press('ArrowRight')

    const saved = page.waitForResponse(
      (response) =>
        response.request().method() === 'PATCH' &&
        /\/api\/v2\/issues\/\d+$/.test(new URL(response.url()).pathname),
    )
    await card.getByRole('button', { name: 'Mark read & save' }).click()
    expect((await saved).ok()).toBeTruthy()

    const statsResponse = page.waitForResponse(
      (response) => new URL(response.url()).pathname === STATS_PATH,
    )
    await page.goto('/reader-stats')
    await expect(page.getByRole('heading', { name: 'Reading Stats' })).toBeVisible()
    const after = await (await statsResponse).json()
    expect(after.total_reads).toBe(initialReads + 1)
    expect(after.today_read).toBe(true)

    const todayCell = page.locator('[data-testid^="reader-stats-day-"]').last()
    await expect(todayCell).toHaveAttribute('aria-label', /[1-9]\d* completed reads/)
    await expect(page.getByRole('link', { name: 'View Reading Stats' })).toHaveCount(0)
    await expect(page.getByRole('link', { name: 'Back to History' })).toHaveAttribute('href', '/history')

    // The History entry point stays reachable from the stats view.
    await page.getByRole('link', { name: 'Back to History' }).click()
    await expect(page.getByRole('link', { name: 'View Reading Stats' })).toBeVisible()
  })
})

// Exercise the built Stats route independently of a reader's real history.
for (const viewport of [{ width: 1382, height: 668 }, { width: 390, height: 844 }]) {
  test(`Stats background stays behind the calendar at ${viewport.width}px (#6871)`, async ({ page }) => {
    await page.setViewportSize(viewport)
    await page.addInitScript(() => localStorage.setItem('auth_token', 'stats-test-token'))
    const requests: number[] = []
    const ranges: string[] = []
    let showcases = 0
    let release!: () => void
    const gate = new Promise<void>(resolve => { release = resolve })
    await page.route('**/api/**', async route => {
      const url = new URL(route.request().url())
      if (url.pathname === '/api/v2/auth/me') {
        return route.fulfill({ json: { id: 1, username: 'reader', is_admin: false, preferences: {} } })
      }
      if (url.pathname === STATS_PATH) {
        const days = Number(url.searchParams.get('days'))
        ranges.push(String(days))
        return route.fulfill({ json: {
          from: '2026-11-01', to: '2026-11-30', timezone: 'UTC', has_any_history: true,
          current_streak: 1, longest_streak: 1, today_read: true, total_reads: 1,
          distinct_issues: 1, top_series: [], rated_issues: 0, average_rating: null, coverage_note: null,
          calendar: Array.from({ length: days }, (_, i) => ({
            date: new Date(Date.UTC(2026, 10, i + 1)).toISOString().slice(0, 10),
            reads: i === 0 ? 1 : 0, weekday: 'Sunday',
          })),
        } })
      }
      if (url.pathname === '/api/v2/ambientCovers') {
        const limit = Number(url.searchParams.get('limit'))
        const first = Number(url.searchParams.get('page_token') ?? '0')
        requests.push(limit)
        await gate
        return route.fulfill({ json: {
          items: Array.from({ length: limit }, (_, i) => ({
            issue_id: first + i + 1, issue_number: String(first + i + 1),
            image_url: `/__stats-art/${first + i + 1}.svg`,
          })),
          next_page_token: String(first + limit),
        } })
      }
      if (url.pathname === '/api/v2/creators/showcase') showcases++
      return route.fulfill({ json: {} })
    })
    await page.route('**/__stats-art/*.svg', route => route.fulfill({
      contentType: 'image/svg+xml',
      body: '<svg xmlns="http://www.w3.org/2000/svg" width="100" height="150"><rect width="100" height="150" fill="orange"/></svg>',
    }))
    await page.goto('/reader-stats', { waitUntil: 'domcontentloaded' })
    const streak = page.getByText('Current streak', { exact: true })
    await expect(streak).toBeInViewport()
    await page.evaluate(() => document.fonts.ready.then(() => undefined))
    const before = await streak.boundingBox()
    release()
    const wall = page.getByTestId('ambient-cover-canvas')
    await expect(wall).toHaveAttribute('data-state', 'ready')
    await expect.poll(() => wall.locator('img').evaluateAll(images =>
      images.filter(img => img instanceof HTMLImageElement && img.naturalWidth > 0).length,
    )).toBeGreaterThan(0)
    await expect(wall).toHaveCSS('pointer-events', 'none')
    await expect(wall).toHaveAttribute('aria-hidden', 'true')
    await expect(page.getByTestId('ambient-cover-scrim')).toBeVisible()
    await expect(page.getByTestId('creator-showcase-strip')).toHaveCount(0)
    expect(await streak.boundingBox()).toEqual(before)
    const box = await wall.boundingBox()
    if (!box) throw new Error('Missing canvas bounds')
    // The shared shell wall covers the viewport behind the page (#7799).
    expect(box.x).toBe(0)
    expect(box.y).toBe(0)
    expect(box.width).toBe(viewport.width)
    expect(box.height).toBe(viewport.height)
    const pause = page.getByRole('button', { name: 'Pause background art' })
    await pause.click()
    await expect(pause).toHaveAttribute('aria-pressed', 'true')
    await page.getByRole('button', { name: 'Year' }).click()
    await expect(page.getByTestId('reader-stats-calendar').getByRole('img')).toHaveCount(365)
    await page.getByText('Read counts by day').click()
    await expect(page.getByRole('table', { name: /Completed reads for each/ })).toBeVisible()
    await expect(wall).toBeInViewport()
    expect(ranges).toEqual(['30', '365'])
    expect(requests.length).toBeGreaterThan(0)
    expect(requests.length).toBeLessThanOrEqual(3)
    // The first page asks for the whole wall, up to the server cap (#8126).
    expect(requests.every(n => n > 0 && n <= 64)).toBe(true)
    expect(showcases).toBe(0)
  })
}
