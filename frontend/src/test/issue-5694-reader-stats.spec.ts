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
