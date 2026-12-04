/**
 * P0-NATIVE-ISSUE: Verify Rust native issue endpoint works in production browser flows.
 *
 * This test verifies that the Rust `PATCH /api/v2/issues/{issue_id}` endpoint
 * (issue #4443) works correctly in authenticated production browser flows.
 *
 * Related issues:
 * - #4443: Rust implementation of PATCH /api/v2/issues/{issue_id}
 * - #4445: App-wide parity: expose direct read/rate on every actionable issue view
 * - #4453: 409 regression fix - Rust doesn't check eligibility, only ownership
 * - #4337: Legacy rating retirement (Route retirement record)
 *
 * The key verification:
 * - The PATCH response comes from the native Rust handler (x-comicpile-api-runtime: rust)
 * - The response schema matches the OpenAPI contract
 * - The rating is persisted correctly
 */
import { expect, type Page } from '@playwright/test'
import { test } from './fixtures'
import { createThread, gotoRollPage, rollPoolThreadByTitle, waitForRollPageReady } from './helpers'
import { openRollCandidates } from './rollCandidates'
import type { IssueReadRateResponse } from '../generated/nativeV2Client'

test.describe('P0-NATIVE-ISSUE: Rust native issue endpoint verification', () => {
  /**
   * Helper to wait for the rate PATCH response and return it.
   */
  async function waitForNativePatchResponse(page: Page): Promise<{
    response: Awaited<ReturnType<typeof page.waitForResponse>>;
  }> {
    const rateResponse = page.waitForResponse(
      (resp) => resp.url().includes('/api/v2/issues/') && resp.request().method() === 'PATCH',
    )
    await page.locator('button[data-testid="save-and-continue"]').click()
    const response = await rateResponse
    return { response }
  }

  test('verified native PATCH request from authenticated user via Roll flow', async ({
    authenticatedPage,
  }) => {
    const page = authenticatedPage

    // Create a thread with issues
    await createThread(page, {
      title: 'Native Patch Verification Thread',
      issues_remaining: 2,
      total_issues: 2,
    })

    await gotoRollPage(page)
    await waitForRollPageReady(page)

    // Roll the die to get an issue in the pool
    await page.locator('#main-die-3d').click()
    await expect(page.locator('[data-roll-pool]')).toBeVisible({ timeout: 15000 })
    await openRollCandidates(page)

    // Click on the thread to open the rating view
    await rollPoolThreadByTitle(page, 'Native Patch Verification Thread').click()
    await expect(page.locator('#rating-input')).toBeVisible({ timeout: 15000 })

    // Submit a rating
    const ratingInput = page.locator('#rating-input')
    await ratingInput.fill('4.5')

    // Wait for the PATCH response from the native endpoint
    const { response } = await waitForNativePatchResponse(page)

    // Verify the response is successful
    expect(await response.ok()).toBeTruthy()

    // Verify the response body matches the expected schema
    // SAFETY: Playwright test response conforms to IssueReadRateResponse OpenAPI schema
    const responseBody = (await response.json()) as IssueReadRateResponse

    // IssueReadRateResponse schema validation
    expect(responseBody.issue).toBeDefined()
    const issue = responseBody.issue
    expect(issue.issue_id).toBeGreaterThan(0)
    expect(issue.thread_id).toBeGreaterThan(0)
    expect(issue.thread_title).toBe('Native Patch Verification Thread')
    expect(issue.issue_number).toBe('1')
    expect(issue.status).toBe('read')
    expect(issue.rating).toBe(4.5)
    expect(issue.read_at).toBeDefined()
    expect(issue.has_confirmed_identity).toBeDefined()
    expect(issue.mapping_state).toBeDefined()

    const thread = responseBody.thread
    expect(thread).toBeDefined()
    expect(thread.thread_id).toBeGreaterThan(0)
    expect(thread.status).toBeDefined()
    expect(thread.issues_remaining).toBeLessThanOrEqual(1)
    expect(thread.next_unread_issue_id).toBeDefined()

    expect(responseBody.read_event_created).toBe(true)
    expect(responseBody.rating_event_created).toBe(true)
    expect(responseBody.replayed).toBe(false)
    expect(responseBody.final_rating).toBe(4.5)

    // CRITICAL VERIFICATION: The response must come from native Rust
    const runtimeHeader = response.headers()['x-comicpile-api-runtime']
    expect(runtimeHeader, 'Native issue endpoint must return rust runtime header').toBe('rust')
  })

  test('verified 404 for non-owned issue from authenticated user', async ({
    authenticatedPage,
  }) => {
    const page = authenticatedPage

    // First, set up authentication headers
    const token = await page.evaluate(() => localStorage.getItem('auth_token'))
    expect(token).toBeTruthy()

    // Attempt to read an issue that definitely doesn't belong to this user
    // Use a very high ID that's unlikely to exist
    const response = await page.request.patch('/api/v2/issues/999999', {
      headers: {
        Authorization: `Bearer ${token}`,
        'Content-Type': 'application/json',
      },
      data: {
        status: 'read',
        idempotency_key: 'test-non-owned-issue',
      },
    })

    // Should get 404 Not Found (issue not found for this reader)
    expect(response.status()).toBe(404)
    const body = await response.json()
    expect(body.detail).toContain('not found')
  })

  test('verified 401 for unauthenticated request to PATCH /api/v2/issues/{id}', async ({
    page,
  }) => {
    // Establish origin before localStorage auth clearing.
    await page.goto('/', { waitUntil: 'domcontentloaded' })

    // Clear any stored auth
    await page.evaluate(() => {
      localStorage.removeItem('auth_token')
      Reflect.deleteProperty(window, '__COMIC_PILE_ACCESS_TOKEN')
    })

    // Attempt to make a PATCH request without authentication
    const response = await page.request.patch('/api/v2/issues/1', {
      data: {
        status: 'read',
        idempotency_key: 'unauth-test',
      },
    })

    expect(response.status()).toBe(401)
  })

  test('verified native runtime for roll_offer source rating', async ({
    authenticatedPage,
  }) => {
    const page = authenticatedPage

    // Create multiple threads
    await createThread(page, {
      title: 'Roll Offer Rating Thread',
      issues_remaining: 3,
      total_issues: 3,
    })

    await gotoRollPage(page)
    await waitForRollPageReady(page)

    // Roll
    await page.locator('#main-die-3d').click()
    await expect(page.locator('[data-roll-pool]')).toBeVisible({ timeout: 15000 })
    await openRollCandidates(page)

    // Click on the thread - this triggers a roll_offer source rating
    await rollPoolThreadByTitle(page, 'Roll Offer Rating Thread').click()
    await expect(page.locator('#rating-input')).toBeVisible({ timeout: 15000 })

    // Submit a 4.5 rating (above threshold, should trigger die stepping)
    const ratingInput = page.locator('#rating-input')
    await ratingInput.fill('4.5')

    const { response } = await waitForNativePatchResponse(page)

    expect(await response.ok()).toBeTruthy()
    // SAFETY: Playwright test response conforms to IssueReadRateResponse OpenAPI schema
    const responseBody = (await response.json()) as IssueReadRateResponse

    // For roll_offer source with rating >= 4.0, die_after should be set
    expect(responseBody.die_after).toBeGreaterThan(0)

    // CRITICAL: Verify native Rust runtime
    expect(response.headers()['x-comicpile-api-runtime']).toBe('rust')
  })

  test('verified same rating resubmission uses a fresh idempotency key', async ({
    authenticatedPage,
  }) => {
    const page = authenticatedPage

    const thread = await createThread(page, {
      title: 'Idempotency Retry Thread',
      issues_remaining: 1,
      total_issues: 1,
    })

    await gotoRollPage(page)
    await waitForRollPageReady(page)

    // Roll and select
    await page.locator('#main-die-3d').click()
    await expect(page.locator('[data-roll-pool]')).toBeVisible({ timeout: 15000 })
    await openRollCandidates(page)
    await rollPoolThreadByTitle(page, 'Idempotency Retry Thread').click()
    await expect(page.locator('#rating-input')).toBeVisible({ timeout: 15000 })

    // Submit first rating
    const ratingInput = page.locator('#rating-input')
    await ratingInput.fill('5')

    const { response: response1 } = await waitForNativePatchResponse(page)

    expect(await response1.ok()).toBeTruthy()
    // SAFETY: Playwright test response conforms to IssueReadRateResponse OpenAPI schema
    const responseBody1 = (await response1.json()) as IssueReadRateResponse
    expect(responseBody1.replayed).toBe(false)
    expect(responseBody1.read_event_created).toBe(true)
    expect(responseBody1.rating_event_created).toBe(true)
    const issueId = responseBody1.issue.issue_id

    // Reopen the SAME issue after first successful rating before second fresh intent
    // (never substitute a different issue). Mark unread, then read+rate again as a
    // fresh UI submission with a fresh idempotency key - not a replay of the first.
    await page.goto(`/thread/${thread.id}`, { waitUntil: 'domcontentloaded' })
    await expect(page.getByRole('heading', { name: 'Idempotency Retry Thread' })).toBeVisible({
      timeout: 15000,
    })

    const issuesToggle = page.getByRole('button', { name: 'Expand' })
    if (await issuesToggle.isVisible().catch(() => false)) {
      await issuesToggle.click()
    }

    const issueTrigger = page.getByTestId(`issue-card-trigger-${issueId}`)
    await expect(issueTrigger).toBeVisible({ timeout: 15000 })
    // Click the action button inside the trigger: the wrapper div can be taller
    // than the button (stretched grid row), so clicking the div's center misses.
    await issueTrigger.locator('button').first().click()

    const card = page.getByTestId('comic-issue-card').filter({ hasText: `#${responseBody1.issue.issue_number}` }).first()
    await expect(card).toBeVisible({ timeout: 15000 })

    const markUnreadResponse = page.waitForResponse(
      (resp) => resp.url().includes(`/api/v2/issues/${issueId}`) && resp.request().method() === 'PATCH',
    )
    await card.getByRole('button', { name: /^Mark unread$/i }).click()
    const unreadResp = await markUnreadResponse
    expect(unreadResp.ok()).toBeTruthy()

    await expect(card.getByRole('button', { name: /Read now/i })).toBeVisible({ timeout: 15000 })
    await card.getByRole('button', { name: /Read now/i }).click()

    const editor = card.getByTestId('comic-issue-rating-editor')
    await expect(editor).toBeVisible({ timeout: 15000 })
    // The rating input is type="range" (max 5.0): drive it with the keyboard
    // — End selects the maximum, 5 — instead of fill(), which is not
    // supported for range inputs.
    await editor.locator('input[name="rating"]').press('End')

    const rateResponse2 = page.waitForResponse(
      (resp) => resp.url().includes(`/api/v2/issues/${issueId}`) && resp.request().method() === 'PATCH',
    )
    await editor.getByRole('button', { name: /Mark read & save/i }).click()
    const response2 = await rateResponse2

    expect(response2.ok()).toBeTruthy()
    // SAFETY: Playwright test response conforms to IssueReadRateResponse OpenAPI schema
    const responseBody2 = (await response2.json()) as IssueReadRateResponse
    expect(responseBody2.replayed).toBe(false)
    // Mark-unread only flips issues.status; the previous `rate` event keeps
    // rating 5, so re-saving 5 is a fresh read but not a rating change
    // (issue_service.rs: rating_changed = requested != old_rating).
    expect(responseBody2.read_event_created).toBe(true)
    expect(responseBody2.rating_event_created).toBe(false)
  })

  test('verified OpenAPI schema compliance for IssueReadRateResponse', async ({
    authenticatedPage,
  }) => {
    const page = authenticatedPage

    await createThread(page, {
      title: 'Schema Compliance Thread',
      issues_remaining: 1,
      total_issues: 1,
    })

    await gotoRollPage(page)
    await waitForRollPageReady(page)

    await page.locator('#main-die-3d').click()
    await expect(page.locator('[data-roll-pool]')).toBeVisible({ timeout: 15000 })
    await openRollCandidates(page)
    await rollPoolThreadByTitle(page, 'Schema Compliance Thread').click()
    await expect(page.locator('#rating-input')).toBeVisible({ timeout: 15000 })

    const ratingInput = page.locator('#rating-input')
    await ratingInput.fill('3.5')

    const { response } = await waitForNativePatchResponse(page)

    expect(await response.ok()).toBeTruthy()
    // SAFETY: Playwright test response conforms to IssueReadRateResponse OpenAPI schema
    const responseBody = (await response.json()) as IssueReadRateResponse

    // Validate all required fields from the OpenAPI schema
    // IssueReadRateResponse required fields
    expect(responseBody).toHaveProperty('issue')
    expect(responseBody).toHaveProperty('thread')
    expect(responseBody).toHaveProperty('read_event_created')
    expect(responseBody).toHaveProperty('rating_event_created')
    expect(responseBody).toHaveProperty('replayed')
    expect(responseBody).toHaveProperty('final_rating')

    // IssueCard required fields
    const issue = responseBody.issue
    expect(issue).toHaveProperty('issue_id')
    expect(issue).toHaveProperty('thread_id')
    expect(issue).toHaveProperty('thread_title')
    expect(issue).toHaveProperty('issue_number')
    expect(issue).toHaveProperty('status')
    expect(issue).toHaveProperty('has_confirmed_identity')
    expect(issue).toHaveProperty('mapping_state')

    // Validate issue status enum values
    const validIssueStatuses = ['read', 'unread', 'skipped']
    expect(validIssueStatuses).toContain(issue.status)

    // Optional fields that should exist but can be null
    expect(issue).toHaveProperty('read_at') // Can be null
    expect(issue).toHaveProperty('rating') // Can be null
    expect(issue).toHaveProperty('comicvine_issue_id') // Can be null
    expect(issue).toHaveProperty('cover_image_url') // Can be null

    // Validate rating type (number or null)
    if (issue.rating !== null) {
      expect(issue.rating).toBeGreaterThanOrEqual(0)
      expect(issue.rating).toBeLessThanOrEqual(5)
    }

    // Validate issue_number as canonical wire string (string or null)
    if (issue.issue_number !== null) {
      expect(issue.issue_number).toEqual(expect.any(String))
      expect(issue.issue_number.length).toBeGreaterThan(0)
    }

    // ThreadProgress required fields
    const thread = responseBody.thread
    expect(thread).toHaveProperty('thread_id')
    expect(thread).toHaveProperty('status')
    expect(thread).toHaveProperty('issues_remaining')

    // Validate thread status enum (a fully read thread reports 'completed')
    const validThreadStatuses = ['active', 'completed']
    expect(validThreadStatuses).toContain(thread.status)

    // Validate issues_remaining type (integer)
    expect(thread.issues_remaining).toBeGreaterThanOrEqual(0)

    // ThreadProgress optional fields
    expect(thread).toHaveProperty('next_unread_issue_id') // Can be null
    expect(thread).toHaveProperty('reading_progress') // Can be null
    expect(thread).toHaveProperty('last_rating') // Can be null

    // Validate last_rating type (number or null)
    if (thread.last_rating !== null) {
      expect(thread.last_rating).toBeGreaterThanOrEqual(0)
      expect(thread.last_rating).toBeLessThanOrEqual(5)
    }

    // Validate reading_progress type per the OpenAPI schema: string or null
    // (the DB column holds free-form strings such as "completed"), never a number.
    if (thread.reading_progress !== null) {
      expect(thread.reading_progress).toEqual(expect.any(String))
    }

    // die_after is optional and null for direct source
    expect(responseBody).toHaveProperty('die_after') // Can be null

    // Validate die_after type (number or null)
    if (responseBody.die_after !== null) {
      expect(responseBody.die_after).toBeGreaterThan(0)
    }
  })
})