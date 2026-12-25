import { expect } from '@playwright/test'
import { test } from './fixtures'
import { waitForState } from './waitForState'
import {
  queueThreadTitle,
  readAppScrollState,
  scrollAppTo,
  scrollAppUntil,
  waitForQueueReady,
} from './helpers'

/**
 * #7627: a Queue continuation cursor can outlive the order it was issued for
 * (a read/rating commit reorders the queue behind the open list). The list
 * endpoint then rejects that cursor with 400.
 *
 * The reader must never see "Couldn't load the next batch": the paged loader
 * drops its pages and restarts from one fresh first page, after which normal
 * incremental loading continues.
 */
test('#7627 restarts the Queue from page one when a next-page cursor is stale', async ({
  authenticatedWithLargeQueuePage,
  allowExpectedBrowserFailures,
}) => {
  const page = authenticatedWithLargeQueuePage
  // The injected cursor rejection is logged by the shared axios interceptor;
  // it is the failure this test is proving the Queue recovers from.
  allowExpectedBrowserFailures.allow(
    { category: 'console', message: 'API Validation Error Details' },
    { category: 'console', message: 'API Error:' },
    // Chromium logs the rejected HTTP response itself ("Failed to load
    // resource: ... 400 (Bad Request)"); no app code can suppress a
    // network-level console entry. Same narrow, per-test allowance as the
    // intentional 400 in issue-6645-library-search-panel.spec.ts and the
    // intentional 503 in queue-boundary-retry.spec.ts.
    { category: 'console', message: '400 (Bad Request)' },
  )
  let rejectedCursor = false
  let restartedFromFirstPage = false

  await page.route('**/api/v2/threads*', async (route) => {
    const url = new URL(route.request().url())
    // Only the active Queue collection; thread detail reads and the
    // completed/excluded collections keep their real responses.
    if (url.pathname !== '/api/v2/threads' || url.searchParams.get('collection')) {
      await route.continue()
      return
    }
    if (!url.searchParams.get('page_token')) {
      if (rejectedCursor) restartedFromFirstPage = true
      await route.continue()
      return
    }
    if (!rejectedCursor) {
      rejectedCursor = true
      await route.fulfill({
        status: 400,
        contentType: 'application/json',
        body: JSON.stringify({
          detail: 'Queue page token does not match current search, sort or browse filter',
        }),
      })
      return
    }
    await route.continue()
  })

  await page.goto('/queue', { waitUntil: 'domcontentloaded' })
  await waitForQueueReady(page)
  await expect(page.getByTestId('queue-thread-item').first()).toBeVisible()

  // Reach the sentinel at the bottom of the first page. A plain scroll loop
  // (instead of the height-growth helper) because the injected rejection
  // shrinks the list instead of growing it.
  for (let attempt = 0; attempt < 100 && !rejectedCursor; attempt += 1) {
    const state = await readAppScrollState(page)
    await scrollAppTo(page, state.rootScrollHeight)
    // Wait for the rejection itself, not a guessed sleep: it returns as
    // soon as the stale cursor is rejected, and scrolling again is the
    // retry when the sentinel has not fired yet.
    await waitForState('stale cursor rejection', () => rejectedCursor, {
      timeoutMs: 250,
      slowMs: 150,
      annotate: (annotation) => test.info().annotations.push(annotation),
    }).catch(() => undefined)
  }
  expect(rejectedCursor).toBe(true)

  // Silent restart, no reader-facing error banner.
  await expect.poll(() => restartedFromFirstPage, { timeout: 10000 }).toBe(true)
  await expect(page.getByText("Couldn't load the next batch of series.")).toHaveCount(0)

  // The restarted chain still appends the rest of the second page.
  await scrollAppUntil(
    page,
    async () => queueThreadTitle(page, 'Test Thread 60').isVisible(),
    'second page after the restart',
  )
  await expect(queueThreadTitle(page, 'Test Thread 60')).toBeVisible({ timeout: 10000 })
})
