/**
 * Shared helpers for CBL replacement review browser tests.
 *
 * Replacement flows drive the real app against the real native service and
 * Postgres; these helpers are only the small API-level fixtures the specs
 * need to set up a same-name owned list, apply it to a plan, or read it back.
 */
import { expect, type Page } from '@playwright/test'
import { authHeaders } from './helpers'

export type ReadingListEntry = { issue_id: number; position: number }

/** Unique display name for one seeded CBL source in a test run. */
export const replacementSourceName = (suffix: number, label: string): string =>
  `${label} Source ${suffix}`

export type ReadingListResponse = {
  id: number
  name: string
  description: string | null
  mode: string
  updated_at: string
  entries: ReadingListEntry[]
}

/** Create a strict reading plan through the real UI. Returns the plan id. */
export async function createReadingPlan(page: Page, name: string): Promise<number> {
  await page.goto('/continuity-plans', { waitUntil: 'domcontentloaded' })
  await page.getByRole('button', { name: 'New Reading Plan' }).click()
  await page.getByRole('heading', { name: 'New Reading Plan' }).waitFor({ state: 'visible' })
  await page.getByLabel('Plan name').fill(name)
  await page.getByRole('radio', { name: /^Strict/i }).check()
  await page.getByRole('button', { name: 'Save plan' }).click()
  await page.waitForURL(/\/continuity-plans\/\d+/)
  const match = page.url().match(/\/continuity-plans\/(\d+)/)
  if (!match) throw new Error(`Plan URL did not contain a plan id: ${page.url()}`)
  return Number(match[1])
}

/** Create a reading list through the real v2 API with default intents. */
export async function createReadingList(
  page: Page,
  name: string,
  description: string,
  issueIds: number[],
  mode: 'strict' | 'loose' = 'strict',
): Promise<number> {
  const headers = await authHeaders(page)
  const response = await page.request.post('/api/v2/reading-lists', {
    headers,
    data: {
      name,
      description,
      mode,
      issue_ids: issueIds,
      entry_intents: Object.fromEntries(
        issueIds.map((issueId) => [issueId, { gate: 'none', skipped: false }]),
      ),
      checkpoint_issue_ids: [],
    },
  })
  if (!response.ok()) throw new Error(`Failed to create reading list: ${response.status()} ${await response.text()}`)
  // SAFETY: the test reads only the id from the created list response
  const created = (await response.json()) as { id: number }
  return created.id
}

/** Read one owned reading list back through the real v2 API. */
export async function getReadingList(page: Page, listId: number): Promise<ReadingListResponse> {
  const headers = await authHeaders(page)
  const response = await page.request.get(`/api/v2/reading-lists/${listId}`, { headers })
  if (!response.ok()) throw new Error(`Failed to read reading list: ${response.status()} ${await response.text()}`)
  // SAFETY: the test reads only the fields listed in ReadingListResponse
  return (await response.json()) as ReadingListResponse
}

/** Apply one owned reading list to a reading plan through the real v2 API. */
export async function applyReadingList(
  page: Page,
  listId: number,
  planId: number,
): Promise<void> {
  const headers = await authHeaders(page)
  const response = await page.request.post(
    `/api/v2/reading-lists/${listId}/reading-plans/${planId}/applications`,
    { headers, data: { lane_id: null } },
  )
  if (!response.ok()) throw new Error(`Failed to apply reading list: ${response.status()} ${await response.text()}`)
}

/** Read whether one thread is blocked by a strict predecessor through the real v2 API. */
export async function isThreadBlocked(page: Page, threadId: number): Promise<boolean> {
  const headers = await authHeaders(page)
  const response = await page.request.get(`/api/v2/threads/${threadId}/eligibility`, { headers })
  if (!response.ok()) throw new Error(`Failed to read thread eligibility: ${response.status()} ${await response.text()}`)
  // SAFETY: the test reads only is_blocked from the eligibility response
  const payload = (await response.json()) as { is_blocked: boolean }
  return payload.is_blocked
}

/** Read one thread's detail (last_rating) through the real v2 API. */
export async function getThread(page: Page, threadId: number): Promise<{ last_rating: number | null }> {
  const headers = await authHeaders(page)
  const response = await page.request.get(`/api/v2/threads/${threadId}`, { headers })
  if (!response.ok()) throw new Error(`Failed to read thread: ${response.status()} ${await response.text()}`)
  // SAFETY: the test reads only last_rating from the thread detail
  return (await response.json()) as { last_rating: number | null }
}

function escapeRegExp(value: string): string {
  return value.replace(/[.*+?^${}()|[\]\\]/g, '\\$&')
}

/**
 * Open the replacement review for one exact seeded source and wait for the
 * review panel to render (both the v1 adoption preview and the v2 guard
 * preview must have completed).
 */
export async function openReplacementReview(page: Page, sourceName: string): Promise<void> {
  await page.getByRole('button', { name: 'Replace using CBL' }).click()
  await page.getByLabel('Search global CBL sources').fill(sourceName)
  await page.getByRole('button', { name: 'Find CBLs' }).click()
  await page.getByRole('button', { name: new RegExp(escapeRegExp(sourceName)) }).click()
  await expect(page.getByTestId('cbl-replace-review')).toBeVisible({ timeout: 15000 })
}
