import { expect, type Page } from '@playwright/test'
import { seedCblSource } from './cblSourceFixture'
import { getAuthToken } from './helpers'

/** Catalog response shape returned by the CBL source list route. */
export const catalogPage = (items: unknown[]) => ({
  items,
  total: items.length,
  catalog_total: items.length,
})

async function getCsrf(page: Page, token: string | null): Promise<string> {
  const response = await page.request.get('/api/v2/auth/csrf', {
    headers: token ? { Authorization: `Bearer ${token}` } : undefined,
  })
  expect(response.ok()).toBeTruthy()
  // SAFETY: the test reads only csrf_token from the response body
  const data = (await response.json()) as { csrf_token?: string }
  expect(data.csrf_token).toBeDefined()
  return data.csrf_token!
}

/** Authenticated JSON headers including the CSRF token for write requests. */
export async function authHeaders(page: Page) {
  const token = await getAuthToken(page)
  expect(token).toBeTruthy()
  const csrf = await getCsrf(page, token)
  return {
    'Content-Type': 'application/json',
    'X-CSRF-Token': csrf,
    Authorization: `Bearer ${token}`,
  }
}

/** First issue id of an owned thread, so tests can build Reading Lists from it. */
export async function getFirstIssueId(page: Page, threadId: number): Promise<number> {
  const headers = await authHeaders(page)
  const response = await page.request.get(`/api/v2/threads/${threadId}/issues`, { headers })
  expect(response.ok(), await response.text()).toBeTruthy()
  // SAFETY: the test reads only the response fields listed in this type
  const data = (await response.json()) as { issues: Array<{ id: number }> }
  expect(data.issues.length).toBeGreaterThan(0)
  return data.issues[0].id
}

/** Create a strict Reading Plan through the UI and return its id. */
export async function createReadingPlan(page: Page, name: string): Promise<number> {
  await page.goto('/continuity-plans', { waitUntil: 'domcontentloaded' })
  await page.getByRole('button', { name: 'New Reading Plan' }).click()
  await expect(page.getByRole('heading', { name: 'New Reading Plan' })).toBeVisible()
  await page.getByLabel('Plan name').fill(name)
  await page.getByRole('radio', { name: /^Strict/i }).check()
  await page.getByRole('button', { name: 'Save plan' }).click()
  await expect(page).toHaveURL(/\/continuity-plans\/\d+/)
  return Number(page.url().match(/\/continuity-plans\/(\d+)/)?.[1])
}

type ReadingListResponse = {
  id: number
  name: string
  description: string | null
  mode: string
  updated_at: string
  entries: Array<{ issue_id: number; position: number }>
}

/** Create an owned Reading List through the v2 API and return its id. */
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
  expect(response.ok(), await response.text()).toBeTruthy()
  // SAFETY: the test reads only the response fields listed in this type
  const created = (await response.json()) as { id: number }
  return created.id
}

/** Read one owned Reading List with its current membership and version. */
export async function getReadingList(page: Page, listId: number): Promise<ReadingListResponse> {
  const headers = await authHeaders(page)
  const response = await page.request.get(`/api/v2/reading-lists/${listId}`, { headers })
  expect(response.ok(), await response.text()).toBeTruthy()
  // SAFETY: the test reads only the response fields listed in this type
  return (await response.json()) as ReadingListResponse
}

/** Apply a Reading List to a Reading Plan so graph waits become stored. */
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
  expect(response.ok(), await response.text()).toBeTruthy()
}

/** Whether the thread is currently blocked by its stored reading dependencies. */
export async function isThreadBlocked(page: Page, threadId: number): Promise<boolean> {
  const headers = await authHeaders(page)
  const response = await page.request.get(
    `/api/v2/threads/${threadId}/eligibility`,
    { headers },
  )
  expect(response.ok(), await response.text()).toBeTruthy()
  // SAFETY: the test reads only is_blocked from the response body
  const payload = (await response.json()) as { is_blocked: boolean }
  return payload.is_blocked
}

/** One saved overlap choice as the overlap-decisions API returns it. */
export interface SavedOverlapDecision {
  continuing_volume_id: string
  waiting_volume_id: string
}

/** Durable reading-session ids, i.e. the reader's recorded read history. */
export async function getReadingSessionIds(page: Page): Promise<number[]> {
  const headers = await authHeaders(page)
  const response = await page.request.get('/api/v2/readingSessions', { headers })
  expect(response.ok(), await response.text()).toBeTruthy()
  // SAFETY: the test reads only the reading-session ids from the response
  const body = (await response.json()) as { reading_sessions?: Array<{ id: number }> }
  return (body.reading_sessions ?? []).map((session) => session.id)
}

/** Read the overlap choices saved on one owned Reading List. */
export async function getOverlapDecisions(
  page: Page,
  listId: number,
): Promise<SavedOverlapDecision[]> {
  const headers = await authHeaders(page)
  const response = await page.request.get(`/api/v2/reading-lists/${listId}/overlap-decisions`, {
    headers,
  })
  expect(response.ok(), await response.text()).toBeTruthy()
  // SAFETY: the test reads only the saved overlap choices from the response
  const body = (await response.json()) as { decisions?: SavedOverlapDecision[] }
  return body.decisions ?? []
}

/** One reviewed replacement entry as rendered by the review panel. */
export type PreviewEntry = {
  cbl_position: number
  cbl_entry_id: number
  series_name: string
  issue_number: string
  series_group_id: string
  adoption_class: string
  adoption_decision: string
  adopted: boolean
  resolved_issue_id: number | null
  resolution_status: string
}

/** One resolved source entry with the review defaults the panel expects. */
export function previewEntry(
  entry: Pick<PreviewEntry, 'series_name' | 'resolved_issue_id'> & Partial<PreviewEntry>,
): PreviewEntry {
  return {
    cbl_position: 0,
    cbl_entry_id: 1,
    issue_number: '1',
    series_group_id: `fixture-${entry.series_name}`,
    adoption_class: 'existing',
    adoption_decision: 'included_existing',
    adopted: true,
    resolution_status: 'resolved_exact',
    ...entry,
  }
}

/**
 * Provision one CBL source for the real replacement service and mock only the
 * source-catalog/source-preview reads the browser uses to choose it.
 *
 * The v2 replacement preview/commit stay real: they read the seeded source and
 * resolve its entries against the owned issues this test created.
 */
export async function prepareCblSource(
  page: Page,
  source: { id: number; name: string },
  entries: PreviewEntry[],
): Promise<void> {
  seedCblSource({
    id: source.id,
    name: source.name,
    entries: entries.map((entry) => {
      if (entry.resolved_issue_id === null) {
        throw new Error(`CBL source entry ${entry.series_name} has no resolved owned issue`)
      }
      return {
        seriesName: entry.series_name,
        issueNumber: entry.issue_number,
        issueId: entry.resolved_issue_id,
      }
    }),
  })
  await page.route('**/api/v2/cblSources*', (route) =>
    route.fulfill({
      json: catalogPage([
        {
          id: source.id,
          name: source.name,
          source_path: `fixture-${source.id}.cbl`,
          source_repository: 'shared/cbls',
          declared_issue_count: entries.length,
          content_hash: `fixture-hash-${source.id}`,
          revision_sha: `fixture-revision-${source.id}`,
        },
      ]),
    }),
  )
  await page.route(`**/api/v1/issue-identity/cbl/${source.id}/adoption-preview`, (route) =>
    route.fulfill({ json: previewBody(source.id, entries) }),
  )
}

/** Deterministic adoption-preview response for a mocked CBL source. */
export function previewBody(sourceListId: number, entries: PreviewEntry[]) {
  return {
    source: {
      source_list_id: sourceListId,
      source_repository: 'shared/cbls',
      source_path: `fixture-${sourceListId}.cbl`,
      content_hash: `fixture-hash-${sourceListId}`,
      revision_sha: `fixture-revision-${sourceListId}`,
    },
    total_positions: entries.length,
    entries,
    summary: {
      reused_existing_count: entries.length,
      missing_would_create_count: 0,
      excluded_count: 0,
      unresolved_count: 0,
      awaiting_opt_in_count: 0,
      final_adopted_count: entries.length,
      final_adopted_order: entries.map((entry) => entry.cbl_position),
      reused_existing_positions: entries.map((entry) => entry.cbl_position),
      missing_would_create_positions: [],
      excluded_positions: [],
      unresolved_positions: [],
      awaiting_opt_in_positions: [],
    },
  }
}
