/**
 * Shared API helpers and fixtures for the CBL replacement review specs.
 * Split out of cbl-replace-review.spec.ts to keep each spec under the
 * source-file size ratchet.
 */
import { execFileSync } from 'node:child_process'
import type { Page } from '@playwright/test'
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
      checkpoint_issue_ids: [],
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
  const response = await page.request.post(
    `/api/v2/comicvine/issues/${issueId}/identity:confirm`,
    { headers, data: { comicvine_issue_id: comicvineIssueId } },
  )
  expect(response.ok(), await response.text()).toBeTruthy()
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
 * The reader's full ReadingSession history. Comparing this before and after
 * an Undo proves the replacement left read history untouched.
 */
export async function getReadingSessions(page: Page): Promise<{
  reading_sessions: unknown[]
  next_page_token: string | null
}> {
  const headers = await authHeaders(page)
  const response = await page.request.get('/api/v2/readingSessions?page_size=100', { headers })
  expect(response.ok(), await response.text()).toBeTruthy()
  // SAFETY: the test compares the whole session list verbatim across Undo
  return (await response.json()) as { reading_sessions: unknown[]; next_page_token: string | null }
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
    throw new Error('Thread volume seeding requires the disposable local Chromium database')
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

/**
 * The authenticated-page fixture lands on `/` (Roll) for a brand-new reader.
 * Since #6497 `GET /v2/roll/bootstrap` is read-only and answers 404
 * "No active session" for a sessionless reader, which the client treats as a
 * valid empty projection; the browser still logs that expected 404.
 */
export function allowSessionlessRollBootstrap(allowExpectedBrowserFailures: {
  allow: (...failures: Array<{ category: 'console'; message: string }>) => void
}): void {
  allowExpectedBrowserFailures.allow({ category: 'console', message: '/v2/roll/bootstrap' })
}
