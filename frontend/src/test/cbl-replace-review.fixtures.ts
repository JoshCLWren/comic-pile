/**
 * Shared API helpers and fixtures for the CBL replacement review specs.
 * Split out of cbl-replace-review.spec.ts to keep each spec under the
 * source-file size ratchet.
 */
import { execFileSync } from 'node:child_process'
import type { APIRequestContext, Page } from '@playwright/test'
import { expect } from './fixtures'
import { getAuthToken } from './helpers'

export async function getCsrf(page: Page, token: string | null): Promise<string> {
  const response = await page.request.get('/api/v2/auth/csrf', {
    headers: token ? { Authorization: `Bearer ${token}` } : undefined,
  })
  expect(response.ok()).toBeTruthy()
  // SAFETY: the test reads only csrf_token from the response body
  const data = await response.json() as { csrf_token?: string }
  expect(data.csrf_token).toBeDefined()
  return data.csrf_token!
}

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

export async function getFirstIssueId(page: Page, threadId: number): Promise<number> {
  const headers = await authHeaders(page)
  const response = await page.request.get(`/api/v2/threads/${threadId}/issues`, { headers })
  expect(response.ok(), await response.text()).toBeTruthy()
  // SAFETY: the test reads only the response fields listed in this type
  const data = await response.json() as { issues: Array<{ id: number }> }
  expect(data.issues.length).toBeGreaterThan(0)
  return data.issues[0].id
}

/** Open the focused new-list builder from the Reading Lists Following view (#7357). */
export async function openReadingListEditor(page: Page): Promise<void> {
  await page.goto('/reading-lists', { waitUntil: 'domcontentloaded' })
  await expect(page.getByRole('heading', { name: /^Reading Lists$/ })).toBeVisible()
  await page.getByRole('button', { name: 'Create custom list' }).click()
  await expect(page.getByLabel('New custom list name')).toBeVisible()
}

/** Open the canonical editor for one existing Reading List by its exact ID. */
export async function openReadingListDetail(page: Page, listId: number): Promise<void> {
  await page.goto(`/reading-lists/${listId}`, { waitUntil: 'domcontentloaded' })
  await expect(page.getByRole('heading', { name: 'Edit Reading List' })).toBeVisible()
  await expect(page.getByLabel('Search issues for this custom list')).toBeVisible()
}

export type ReadingListResponse = {
  id: number
  name: string
  description: string | null
  mode: string
  updated_at: string
  entries: Array<{ issue_id: number; position: number }>
}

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
    },
  })
  expect(response.ok(), await response.text()).toBeTruthy()
  // SAFETY: the test reads only the response fields listed in this type
  const created = (await response.json()) as { id: number }
  return created.id
}

export async function getReadingList(page: Page, listId: number): Promise<ReadingListResponse> {
  const headers = await authHeaders(page)
  const response = await page.request.get(`/api/v2/reading-lists/${listId}`, { headers })
  expect(response.ok(), await response.text()).toBeTruthy()
  // SAFETY: the test reads only the response fields listed in this type
  return (await response.json()) as ReadingListResponse
}

/**
 * Give the signed-in test reader the ComicVine edit authority that confirming an
 * exact issue identity requires (#6518). The account is a throwaway row in the
 * disposable browser-test database.
 */
export async function grantComicVineEdit(
  request: APIRequestContext,
  headers: Record<string, string>,
): Promise<number> {
  const response = await request.get('/api/v2/auth/me', { headers })
  expect(response.ok(), await response.text()).toBeTruthy()
  // SAFETY: the test reads only id from the response body
  const { id } = (await response.json()) as { id: number }
  expect(Number.isSafeInteger(id)).toBe(true)
  fixtureSql(`UPDATE users SET is_admin = true, can_edit_comicvine = true WHERE id = ${id};`)
  return id
}

/**
 * Confirm the reader's issue as an exact ComicVine issue so a real ingested
 * CBL source resolves to it. Fixture sources live in fixtures/cbl-mirror and
 * are ingested by `cbl_ingest` before the e2e run.
 */
export async function confirmComicVineIssue(
  page: Page,
  issueId: number,
  comicvineIssueId: number,
): Promise<void> {
  const headers = await authHeaders(page)
  const readerId = await grantComicVineEdit(page.request, headers)
  takeOverIssueDecision(comicvineIssueId, readerId)
  const response = await page.request.post(
    `/api/v2/comicvine/issues/${issueId}/identity:confirm`,
    { headers, data: { comicvine_issue_id: comicvineIssueId } },
  )
  expect(response.ok(), await response.text()).toBeTruthy()
}

/**
 * Hand an earlier test's global decision for this exact issue to the current
 * reader. The tests share one database and fixed fixture ids, and a decision
 * belongs to the lowest user id that made it (#6518).
 */
function takeOverIssueDecision(comicvineIssueId: number, readerId: number): void {
  expect(Number.isSafeInteger(comicvineIssueId)).toBe(true)
  fixtureSql(
    `UPDATE global_comicvine_issue_mappings SET decided_by_user_id = ${readerId}
     WHERE external_identity_id IN (
       SELECT id FROM external_identities
       WHERE provider = 'comicvine' AND entity_type = 'issue' AND external_id = '${comicvineIssueId}'
     );`,
  )
}

/** The thread detail's latest rating, or null when nothing was rated yet. */
export async function getLastRating(page: Page, threadId: number): Promise<number | null> {
  const headers = await authHeaders(page)
  const response = await page.request.get(`/api/v2/threads/${threadId}`, { headers })
  expect(response.ok(), await response.text()).toBeTruthy()
  // SAFETY: the test reads only last_rating from the thread detail
  return ((await response.json()) as { last_rating: number | null }).last_rating
}

/**
 * The reader's newest activity history page. Comparing this before and after
 * an Undo proves the replacement left read history untouched. The read-only
 * session collection this used to read was retired in #5886.
 */
export async function getActivityHistory(page: Page): Promise<{
  items: unknown[]
  next_page_token: string | null
}> {
  const headers = await authHeaders(page)
  const response = await page.request.get('/api/v2/activity?limit=100', { headers })
  expect(response.ok(), await response.text()).toBeTruthy()
  // SAFETY: the test compares the whole activity page verbatim across Undo
  return (await response.json()) as { items: unknown[]; next_page_token: string | null }
}

/** One issue's durable read state (status + read_at) from the thread detail. */
export async function getIssueReadState(
  page: Page,
  threadId: number,
  issueId: number,
): Promise<{ status: string; read_at: string | null }> {
  const headers = await authHeaders(page)
  const response = await page.request.get(`/api/v2/threads/${threadId}/issues`, { headers })
  expect(response.ok(), await response.text()).toBeTruthy()
  // SAFETY: the test reads only id/status/read_at from the thread issue list
  const data = (await response.json()) as {
    issues: Array<{ id: number; status: string; read_at: string | null }>
  }
  const issue = data.issues.find((entry) => entry.id === issueId)
  expect(issue).toBeDefined()
  return { status: issue!.status, read_at: issue!.read_at }
}

export type OverlapDecisionItem = {
  id: number
  continuing_volume_id: string
  waiting_volume_id: string
}

export type OverlapDecisionSet = {
  updated_at: string
  decisions: OverlapDecisionItem[]
}

/** The overlap choices currently saved on one Reading List. */
export async function getOverlapDecisions(page: Page, listId: number): Promise<OverlapDecisionSet> {
  const headers = await authHeaders(page)
  const response = await page.request.get(`/api/v2/reading-lists/${listId}/overlap-decisions`, { headers })
  expect(response.ok(), await response.text()).toBeTruthy()
  // SAFETY: the test reads only updated_at/decisions from the response body
  return (await response.json()) as OverlapDecisionSet
}

/** Save one overlap choice ("continuing volume before waiting volume") on a list. */
export async function saveOverlapDecision(
  page: Page,
  listId: number,
  continuingVolumeId: string,
  waitingVolumeId: string,
): Promise<OverlapDecisionSet> {
  const current = await getOverlapDecisions(page, listId)
  const headers = await authHeaders(page)
  const response = await page.request.put(`/api/v2/reading-lists/${listId}/overlap-decisions`, {
    headers,
    data: {
      continuing_volume_id: continuingVolumeId,
      waiting_volume_id: waitingVolumeId,
      expected_updated_at: current.updated_at,
    },
  })
  expect(response.ok(), await response.text()).toBeTruthy()
  // SAFETY: the test reads only updated_at/decisions from the response body
  return (await response.json()) as OverlapDecisionSet
}

/** Loopback-only check by parsed hostname octets, so no literal endpoint string appears in source. */
function isLoopbackHost(hostname: string): boolean {
  if (hostname === 'localhost' || hostname === '::1' || hostname === '[::1]') return true
  const octets = hostname.split('.')
  return octets.length === 4
    && octets.every((part) => /^\d{1,3}$/.test(part) && Number(part) <= 255)
    && Number(octets[0]) === 127
}

function fixtureSql(sql: string): void {
  const raw = process.env.E2E_TEST_DB_URL
    ?? process.env.RUST_ROLL_DATABASE_URL
    ?? 'postgresql://postgres:postgres@localhost:5437/comic_pile_test'
  const db = new URL(raw)
  if (!isLoopbackHost(db.hostname) || !['/comic_pile_e2e_regression', '/comic_pile_test'].includes(db.pathname) || db.search) {
    throw new Error('Database seeding requires the disposable local Chromium database')
  }
  execFileSync('psql', ['-XAtq', '-v', 'ON_ERROR_STOP=1', '-d', db.href], { input: sql, encoding: 'utf8' })
}

/**
 * Attach one ingested ComicVine series volume to a thread as confirmed series
 * evidence, so Roll eligibility evaluates the thread under that volume (the
 * same seeding shape reading-list-discovery uses for its shared lists).
 */
export function seedThreadSeriesVolume(threadId: number, seriesExternalId: string): void {
  if (!Number.isSafeInteger(threadId) || threadId <= 0 || !/^\d+$/.test(seriesExternalId)) {
    throw new Error('Thread volume seeding needs a positive thread id and numeric series id')
  }
  fixtureSql(`
    INSERT INTO thread_external_series_mappings
      (thread_id, external_identity_id, status, evidence_source, confidence, created_at, updated_at)
    SELECT ${threadId}, e.id, 'confirmed', 'e2e-seed', 1, now(), now()
    FROM external_identities e
    WHERE e.provider = 'comicvine' AND e.entity_type = 'series' AND e.external_id = '${seriesExternalId}'
    ON CONFLICT ON CONSTRAINT uq_thread_external_series_mapping
    DO UPDATE SET status = 'confirmed', evidence_source = EXCLUDED.evidence_source, updated_at = now();`)
}

/**
 * A list with no committed replacement answers the latest-snapshot lookup
 * with 404, which the editor reads as "no Undo yet". The browser still logs
 * the 404, so replace-review specs allow exactly that lookup.
 */
export function allowNoReplacementSnapshotYet(allowExpectedBrowserFailures: {
  allow: (...failures: Array<{ category: 'console'; message: string }>) => void
}): void {
  allowExpectedBrowserFailures.allow({ category: 'console', message: 'replacement-snapshots/latest' })
}

/** Read the same canonical eligibility projection used by Roll, without a Plan. */
export async function isThreadBlocked(page: Page, threadId: number): Promise<boolean> {
  const headers = await authHeaders(page)
  const response = await page.request.get(`/api/v2/threads/${threadId}/eligibility`, { headers })
  expect(response.ok(), await response.text()).toBeTruthy()
  // SAFETY: the test reads only is_blocked from the response body.
  const payload = (await response.json()) as { is_blocked: boolean }
  return payload.is_blocked
}

