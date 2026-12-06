import { expect, type Page } from '@playwright/test'
import { SELECTORS, authHeaders } from './helpers'

/** Matches the retired per-thread pending-selection write (`/threads/{id}/<verb>-pending`). */
export const RETIRED_PENDING_HANDOFF = /\/threads\/\d+\/[a-z]+-pending(?:[/?]|$)/

/**
 * Make `threadId` the pending Roll offer through the supported v2 offer route.
 * Every other thread is passed as an exclusion hint, so the pool has exactly
 * one candidate and the offer is deterministic without any server-side
 * pending-selection mutation.
 */
export async function offerThreadAsPending(page: Page, threadId: number): Promise<void> {
  const headers = await authHeaders(page)
  // The offer writes into the reader's active session. Resolve-or-create it
  // first so the call cannot race the Roll page's own bootstrap POST.
  const session = await page.request.post('/api/v2/readingSessions', {
    headers,
    data: {},
  })
  expect(session.ok(), await session.text()).toBeTruthy()
  const otherThreadIds: number[] = []
  let pageToken: string | undefined
  do {
    const query = pageToken ? `?page_token=${encodeURIComponent(pageToken)}` : ''
    const listed = await page.request.get(`/api/v2/threads${query}`, { headers })
    expect(listed.ok(), await listed.text()).toBeTruthy()
    // SAFETY: the test reads only the thread ids and the continuation token
    const body = (await listed.json()) as {
      threads?: Array<{ id: number }>
      next_page_token?: string | null
    }
    for (const thread of body.threads ?? []) {
      if (thread.id !== threadId) otherThreadIds.push(thread.id)
    }
    pageToken = body.next_page_token || undefined
  } while (pageToken)

  const offer = await page.request.post('/api/v2/roll/offer', {
    headers,
    data: {
      snoozed_thread_ids: otherThreadIds,
      idempotency_key: `e2e-pending-${threadId}-${Date.now()}`,
    },
  })
  expect(offer.ok(), `roll offer failed: ${offer.status()} ${await offer.text()}`).toBeTruthy()
  // SAFETY: the test reads only the offered thread id
  expect(((await offer.json()) as { thread_id: number }).thread_id).toBe(threadId)
}

export async function navigateToRatePage(page: Page): Promise<void> {
  const headers = await authHeaders(page)
  const threadsResponse = await page.request.get('/api/v2/threads', { headers })
  const threadsData = await threadsResponse.json()
  const threads = threadsData.threads ?? threadsData
  expect(threads.length).toBeGreaterThan(0)

  await offerThreadAsPending(page, threads[0].id)

  await page.goto('/')
  await expect(page.locator(SELECTORS.rate.ratingInput)).toBeVisible()
}

/**
 * Uncheck a saved manual entry in the Replace review and give the explicit
 * "these saved manual entries will be removed" confirmation the panel requires
 * before Confirm replacement is enabled.
 */
export async function dropSavedEntryAndConfirm(page: Page, issueId: number): Promise<void> {
  await page.getByTestId(`toggle-${issueId}`).uncheck()
  await page.getByTestId('confirm-manual-removal').check()
}
