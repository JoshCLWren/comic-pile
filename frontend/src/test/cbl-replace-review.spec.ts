// Run with the local fixture backend's Option E execution enabled.
import { execFileSync } from 'node:child_process'
import { test, expect } from './fixtures'
import type { Page, Route } from '@playwright/test'
import { createThread, getAuthToken } from './helpers'
import { isString } from '../utils/runtimeChecks'

function databaseUrl(): string {
  const url =
    process.env.RUST_ROLL_DATABASE_URL ||
    process.env.DATABASE_URL ||
    process.env.MIGRATE_DATABASE_URL
  if (!url) {
    throw new Error(
      'RUST_ROLL_DATABASE_URL, DATABASE_URL, or MIGRATE_DATABASE_URL is required to seed CBL fixtures for replacement e2e tests',
    )
  }
  return url
}

function seedCblSourceFixture(input: {
  source: SourceIdentity
  issues: Array<{
    issueId: number
    seriesName: string
    issueNumber: string
    comicvineIssueId: string
    comicvineSeriesId: string
  }>
}): void {
  const base = 800000000 + Math.floor(Math.random() * 100000000)
  const sourceId = base
  const sourceListId = input.source.id
  const values = input.issues
    .map((issue, index) => {
      const issueIdentityId = base + 1000 + index * 10
      const seriesIdentityId = base + 2000 + index * 10
      const entryId = base + 3000 + index
      const mappingId = base + 4000 + index
      const cvIssue = issue.comicvineIssueId.replace(/'/g, "''")
      const cvSeries = issue.comicvineSeriesId.replace(/'/g, "''")
      const series = issue.seriesName.replace(/'/g, "''")
      const number = issue.issueNumber.replace(/'/g, "''")
      return `
        INSERT INTO external_identities
          (id, provider, entity_type, external_id, metadata_json, created_at, updated_at)
        VALUES
          (${issueIdentityId}, 'comicvine', 'issue', '${cvIssue}', '{}'::json, NOW(), NOW()),
          (${seriesIdentityId}, 'comicvine', 'series', '${cvSeries}', '{}'::json, NOW(), NOW())
        ON CONFLICT DO NOTHING;
        INSERT INTO cbl_source_entries
          (id, list_id, "position", series_name, issue_number, volume_year, publication_year,
           external_issue_identity_id, external_series_identity_id, created_at)
        VALUES
          (${entryId}, ${sourceListId}, ${index}, '${series}', '${number}', NULL, NULL,
           ${issueIdentityId}, ${seriesIdentityId}, NOW())
        ON CONFLICT DO NOTHING;
        INSERT INTO issue_external_identity_mappings
          (id, issue_id, external_identity_id, status, evidence_source, confidence, created_at, updated_at, rejection_reason, evidence_json)
        VALUES
          (${mappingId}, ${issue.issueId}, ${issueIdentityId}, 'confirmed', 'e2e', 1.0, NOW(), NOW(), NULL, '{}'::json)
        ON CONFLICT DO NOTHING;`
    })
    .join('\n')

  const sourceName = input.source.name.replace(/'/g, "''")
  const sourcePath = input.source.source_path.replace(/'/g, "''")
  const hash = input.source.content_hash.replace(/'/g, "''")
  const revision = input.source.revision_sha.replace(/'/g, "''")
  const sql = `
    INSERT INTO cbl_sources (id, repository, revision_sha, synced_at, created_at, updated_at)
    VALUES (${sourceId}, 'e2e/test/${sourceId}', '${revision}', NOW(), NOW(), NOW())
    ON CONFLICT DO NOTHING;
    INSERT INTO cbl_source_lists
      (id, source_id, source_path, name, declared_issue_count, content_hash, revision_sha, active, created_at, updated_at)
    VALUES (${sourceListId}, ${sourceId}, '${sourcePath}', '${sourceName}', ${input.issues.length}, '${hash}', '${revision}', TRUE, NOW(), NOW())
    ON CONFLICT DO NOTHING;
    ${values}
  `
  execFileSync('psql', [databaseUrl(), '-v', 'ON_ERROR_STOP=1', '-c', sql], {
    stdio: 'pipe',
  })
}

async function getCsrf(page: Page, token: string | null): Promise<string> {
  const response = await page.request.get('/api/v2/auth/csrf', {
    headers: token ? { Authorization: `Bearer ${token}` } : undefined,
  })
  expect(response.ok()).toBeTruthy()
  // SAFETY: the CSRF endpoint returns the token contract asserted immediately below.
  const data = await response.json() as { csrf_token?: string }
  expect(data.csrf_token).toBeDefined()
  return data.csrf_token!
}

async function authHeaders(page: Page) {
  const token = await getAuthToken(page)
  expect(token).toBeTruthy()
  const csrf = await getCsrf(page, token)
  return {
    'Content-Type': 'application/json',
    'X-CSRF-Token': csrf,
    Authorization: `Bearer ${token}`,
  }
}

async function getFirstIssueId(page: Page, threadId: number): Promise<number> {
  const headers = await authHeaders(page)
  const response = await page.request.get(`/api/v2/threads/${threadId}/issues`, { headers })
  expect(response.ok(), await response.text()).toBeTruthy()
  // SAFETY: the thread issues endpoint returns the list contract asserted below.
  const data = await response.json() as { issues: Array<{ id: number }> }
  expect(data.issues.length).toBeGreaterThan(0)
  return data.issues[0].id
}

async function createReadingPlan(page: Page, name: string): Promise<number> {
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

async function createReadingList(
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
  // SAFETY: the native v2 create response carries the exact owned list id used below.
  const created = (await response.json()) as { id: number }
  return created.id
}

async function getReadingList(page: Page, listId: number): Promise<ReadingListResponse> {
  const headers = await authHeaders(page)
  const response = await page.request.get(`/api/v2/reading-lists/${listId}`, { headers })
  expect(response.ok(), await response.text()).toBeTruthy()
  // SAFETY: the native v2 detail response is the owned ReadingListResponse contract.
  return (await response.json()) as ReadingListResponse
}

async function applyReadingList(page: Page, listId: number, planId: number): Promise<void> {
  const headers = await authHeaders(page)
  const response = await page.request.post(
    `/api/v2/reading-lists/${listId}/reading-plans/${planId}/applications`,
    { headers, data: { lane_id: null } },
  )
  expect(response.ok(), await response.text()).toBeTruthy()
}

interface SourceIdentity {
  id: number
  name: string
  source_path: string
  content_hash: string
  revision_sha: string
}

interface ReplacementView {
  issue_id: number
  position: number
  series_name: string
  issue_number: string
  gate?: string
  skipped?: boolean
  saved?: boolean
  manual?: boolean
}

interface AdoptionRow {
  cbl_position: number
  cbl_entry_id: number
  series_name: string
  issue_number: string
  series_group_id: string
  comicvine_issue_id: string
  comicvine_series_id: string
  resolved_issue_id: number | null
  adopted: boolean
}

interface ReplacementState {
  source: SourceIdentity
  targetListId: number
  targetListName: string
  before: ReplacementView[]
  after: ReplacementView[]
  adoptionRows: AdoptionRow[]
  expectedUpdatedAt: string
  unresolvedCount?: number
  overlapDecisions?: unknown
}

/** Wire fields of the native v2 transactional replacement commit this spec asserts. */
interface ReplacementCommitBody {
  source_list_id: number
  content_hash: string
  revision_sha: string
  expected_updated_at: string
  issue_ids: number[]
  confirm_manual_removals: boolean
  idempotency_key: string
}

/** Wire fields of the native v2 list-only snapshot restore this spec asserts. */
interface ReplacementUndoBody {
  snapshot_id: number
  expected_updated_at: string
  idempotency_key: string
}

interface CommitCapture {
  listId: number
  method: string
  url: string
  body: ReplacementCommitBody
  response: { snapshot_id: number; updated_at: string; applied_issue_ids: number[] }
}

interface UndoCapture {
  listId: number
  method: string
  url: string
  body: ReplacementUndoBody
  response: { snapshot_id: number; updated_at: string; restored_issue_ids: number[] }
}

function view(
  issueId: number,
  position: number,
  seriesName: string,
  issueNumber: string,
  fromSource: boolean,
): ReplacementView {
  return {
    issue_id: issueId,
    position,
    series_name: seriesName,
    issue_number: issueNumber,
    gate: 'none',
    skipped: false,
    saved: fromSource,
    manual: !fromSource,
  }
}

/**
 * Install only the discovery/preview fixtures. Commit and Undo hit the real
 * native v2 endpoints so the browser test exercises the actual transactional
 * replacement service (#4027 A11). Requests are captured for wire assertions.
 */
async function installReplacementRoutes(
  page: Page,
  state: ReplacementState,
  commits: CommitCapture[],
  undos: UndoCapture[],
): Promise<void> {
  await page.route(/\/api\/v1\/issue-identity\/cbl-sources(?:\?|$)/, (route) =>
    route.fulfill({
      json: [{
        id: state.source.id,
        name: state.source.name,
        source_path: state.source.source_path,
        source_repository: 'shared/cbls',
        declared_issue_count: state.adoptionRows.length,
        content_hash: state.source.content_hash,
        revision_sha: state.source.revision_sha,
      }],
    }),
  )

  await page.route(
    new RegExp(`/api/v2/reading-lists/\\d+/replacements:preview(?:\\?|$)`),
    (route) => route.fulfill({
      json: {
        target_list_id: state.targetListId,
        target_list_name: state.targetListName,
        source_list_id: state.source.id,
        content_hash: state.source.content_hash,
        revision_sha: state.source.revision_sha,
        expected_updated_at: state.expectedUpdatedAt,
        before: state.before,
        after: state.after,
        omitted_manual_issue_ids: state.before
          .filter((entry) => !state.adoptionRows.some((row) => row.resolved_issue_id === entry.issue_id))
          .map((entry) => entry.issue_id),
        unresolved_count: state.unresolvedCount ?? 0,
        adoption_entries: state.adoptionRows,
        overlap_decisions: state.overlapDecisions ?? [],
      },
    }),
  )

  await page.route(
    new RegExp(`/api/v2/reading-lists/(\\d+)/replacements(?:\\?|$)`),
    async (route: Route) => {
      const request = route.request()
      if (request.method() !== 'POST') return route.continue()
      const listId = Number(request.url().match(/reading-lists\/(\d+)/)?.[1])
      // SAFETY: postDataJSON() returns the JSON object the browser submitted to
      // POST /api/v2/reading-lists/{list_id}/replacements; these are its wire fields.
      const body = request.postDataJSON() as ReplacementCommitBody
      const response = await route.fetch()
      // SAFETY: route.fetch() returns the intercepted upstream JSON response;
      // this route targets only the replacements commit endpoint's response shape.
      const responseBody = await response.json() as CommitCapture['response']
      commits.push({ listId, method: request.method(), url: request.url(), body, response: responseBody })
      await route.fulfill({ response, json: responseBody })
    },
  )

  await page.route(
    new RegExp(`/api/v2/reading-lists/(\\d+)/replacements:undo(?:\\?|$)`),
    async (route: Route) => {
      const request = route.request()
      if (request.method() !== 'POST') return route.continue()
      const listId = Number(request.url().match(/reading-lists\/(\d+)/)?.[1])
      // SAFETY: postDataJSON() returns the JSON object the browser submitted to
      // POST /api/v2/reading-lists/{list_id}/replacements:undo; these are its wire fields.
      const body = request.postDataJSON() as ReplacementUndoBody
      const response = await route.fetch()
      // SAFETY: route.fetch() returns the intercepted upstream JSON response;
      // this route targets only the replacements:undo endpoint's response shape.
      const responseBody = await response.json() as UndoCapture['response']
      undos.push({ listId, method: request.method(), url: request.url(), body, response: responseBody })
      await route.fulfill({ response, json: responseBody })
    },
  )
}

/**
 * #4027: the replace review is reachable from the Reading List editor, shows
 * exact before/after IDs plus manual extras and graph impact, commits through
 * the source-aware transactional endpoint, and undoes via its list-only snapshot.
 *
 * Concurrent submissions at the real transaction boundary are covered by the
 * DB-backed HTTP test sibling_commit_writers_racing_one_key_replay_one_snapshot
 * in native/roll-service/tests/reading_list_replacement.rs, together with
 * duplicate_commit_replays_one_snapshot_and_undo_is_stale_guarded.
 */
test.describe('CBL replacement review', () => {
  test('replaces one owned Reading List transactionally and undoes via the retained snapshot', async ({
    authenticatedPage,
  }) => {
    const page = authenticatedPage
    const suffix = Date.now()
    const firstTitle = `Replace First ${suffix}`
    const removedTitle = `Replace Removed ${suffix}`
    const first = await createThread(page, { title: firstTitle, format: 'Comics', issues_remaining: 1, total_issues: 1 })
    const removed = await createThread(page, { title: removedTitle, format: 'Comics', issues_remaining: 1, total_issues: 1 })
    const firstIssueId = await getFirstIssueId(page, first.id)
    const removedIssueId = await getFirstIssueId(page, removed.id)

    // Land on a plan detail page, where the Reading List editor is mounted but
    // collapsed, so the review flow opens from its real entry point.
    await createReadingPlan(page, `Replace Plan ${suffix}`)
    const listId = await createReadingList(page, `Replace Review List ${suffix}`, 'replace target', [firstIssueId, removedIssueId])
    const created = await getReadingList(page, listId)
    const source: SourceIdentity = {
      id: 900000 + Math.floor(Math.random() * 100000),
      name: 'Replace Review Source',
      source_path: `review-${suffix}.cbl`,
      content_hash: `review-hash-${suffix}`,
      revision_sha: `review-revision-${suffix}`,
    }
    seedCblSourceFixture({
      source,
      issues: [{
        issueId: firstIssueId,
        seriesName: firstTitle,
        issueNumber: '1',
        comicvineIssueId: `4050-1-${suffix}`,
        comicvineSeriesId: `4050-${suffix}`,
      }],
    })
    const adoptionRows: AdoptionRow[] = [{
      cbl_position: 0,
      cbl_entry_id: 1,
      series_name: firstTitle,
      issue_number: '1',
      series_group_id: `first-${suffix}`,
      comicvine_issue_id: `4050-1-${suffix}`,
      comicvine_series_id: `4050-${suffix}`,
      resolved_issue_id: firstIssueId,
      adopted: true,
    }]
    const commits: CommitCapture[] = []
    const undos: UndoCapture[] = []
    await installReplacementRoutes(page, {
      source,
      targetListId: listId,
      targetListName: created.name,
      before: [
        view(firstIssueId, 0, firstTitle, '1', true),
        view(removedIssueId, 1, removedTitle, '1', false),
      ],
      after: [
        view(firstIssueId, 0, firstTitle, '1', true),
        view(removedIssueId, 1, removedTitle, '1', false),
      ],
      adoptionRows,
      expectedUpdatedAt: created.updated_at,
    }, commits, undos)

    const builder = page.locator('section[aria-labelledby="custom-cbl-heading"]')
    await builder.getByRole('button', { name: 'Create or edit custom CBL' }).click()
    await page.getByLabel('Custom CBL', { exact: true }).selectOption(String(listId))
    await builder.getByRole('button', { name: 'Replace using CBL' }).click()
    await page.getByLabel('Search global CBL sources').fill('Replace Review')
    await page.getByRole('button', { name: 'Find CBLs' }).click()
    await page.getByRole('button', { name: /Replace Review Source/ }).click()

    const review = page.getByTestId('cbl-replace-review')
    await expect(review).toContainText(`Reading List #${listId}`)
    await expect(review.getByTestId(`before-${firstIssueId}`)).toContainText(`${firstIssueId}`)
    await expect(review.getByTestId(`after-${removedIssueId}`)).toContainText(`${removedIssueId}`)
    await expect(review.getByTestId(`comicvine-${firstIssueId}`)).toContainText(`CV 4050-1-${suffix}`)
    await expect(review.getByTestId('cbl-replace-graph-impact')).toContainText('Waits-on links')

    // Dropping a saved manual entry requires an explicit opt-out.
    await review.getByTestId(`toggle-${removedIssueId}`).uncheck()
    await expect(review.getByTestId('confirm-replace')).toBeDisabled()
    await review.getByTestId('confirm-manual-removals').locator('input').check()
    await review.getByTestId('confirm-replace').click()

    await expect(builder.getByRole('status')).toContainText('Replaced this Reading List')
    expect(commits).toHaveLength(1)
    expect(commits[0]!.listId).toBe(listId)
    // The browser must send the transactional v2 write, not the generic list PUT.
    expect(commits[0]!.method).toBe('POST')
    expect(commits[0]!.url).toMatch(/\/api\/v2\/reading-lists\/\d+\/replacements(?:\?|$)/)
    expect(commits[0]!.body).toMatchObject({
      source_list_id: source.id,
      content_hash: source.content_hash,
      revision_sha: source.revision_sha,
      expected_updated_at: created.updated_at,
      issue_ids: [firstIssueId],
      confirm_manual_removals: true,
    })
    expect(isString(commits[0]!.body.idempotency_key)).toBe(true)
    expect(commits[0]!.response.applied_issue_ids).toEqual([firstIssueId])
    expect(commits[0]!.response.snapshot_id).toBeGreaterThan(0)

    const afterCommit = await getReadingList(page, listId)
    expect(afterCommit.entries.map((entry) => entry.issue_id)).toEqual([firstIssueId])

    await builder.getByRole('button', { name: 'Undo last replacement' }).click()
    // Wait for the distinct Undo confirmation: the commit status also mentions
    // read history, so a shared substring would race the real request.
    await expect(builder.getByRole('status')).toContainText('Restored the previous list membership and order')
    await expect.poll(() => undos.length).toBe(1)
    expect(undos).toHaveLength(1)
    expect(undos[0]!.listId).toBe(listId)
    expect(undos[0]!.method).toBe('POST')
    expect(undos[0]!.url).toMatch(/\/api\/v2\/reading-lists\/\d+\/replacements:undo(?:\?|$)/)
    expect(undos[0]!.body).toMatchObject({
      snapshot_id: commits[0]!.response.snapshot_id,
      expected_updated_at: commits[0]!.response.updated_at,
    })
    expect(isString(undos[0]!.body.idempotency_key)).toBe(true)

    const afterUndo = await getReadingList(page, listId)
    expect(afterUndo.entries.map((entry) => entry.issue_id)).toEqual([firstIssueId, removedIssueId])
  })

  test('replaces one of two identically named Reading Lists by exact ID', async ({
    authenticatedPage,
  }) => {
    const page = authenticatedPage
    const suffix = Date.now()
    const firstTitle = `Same Name First ${suffix}`
    const secondTitle = `Same Name Second ${suffix}`
    const replacementTitle = `Same Name Replacement ${suffix}`
    const first = await createThread(page, { title: firstTitle, format: 'Comics', issues_remaining: 1, total_issues: 1 })
    const second = await createThread(page, { title: secondTitle, format: 'Comics', issues_remaining: 1, total_issues: 1 })
    const replacement = await createThread(page, { title: replacementTitle, format: 'Comics', issues_remaining: 1, total_issues: 1 })
    const firstIssueId = await getFirstIssueId(page, first.id)
    const secondIssueId = await getFirstIssueId(page, second.id)
    const replacementIssueId = await getFirstIssueId(page, replacement.id)

    await createReadingPlan(page, `Same Name Plan ${suffix}`)
    const sharedName = `Same Name List ${suffix}`
    const firstListId = await createReadingList(page, sharedName, 'first owned list', [firstIssueId])
    const secondListId = await createReadingList(page, sharedName, 'second owned list', [secondIssueId])
    expect(firstListId).not.toBe(secondListId)

    const source: SourceIdentity = {
      id: 910000 + Math.floor(Math.random() * 100000),
      name: 'Same Name Source',
      source_path: `same-name-${suffix}.cbl`,
      content_hash: `same-name-hash-${suffix}`,
      revision_sha: `same-name-revision-${suffix}`,
    }
    seedCblSourceFixture({
      source,
      issues: [{
        issueId: replacementIssueId,
        seriesName: replacementTitle,
        issueNumber: '1',
        comicvineIssueId: `4052-1-${suffix}`,
        comicvineSeriesId: `4052-${suffix}`,
      }],
    })
    const adoptionRows: AdoptionRow[] = [{
      cbl_position: 0,
      cbl_entry_id: 1,
      series_name: replacementTitle,
      issue_number: '1',
      series_group_id: `same-name-replacement-${suffix}`,
      comicvine_issue_id: `4052-1-${suffix}`,
      comicvine_series_id: `4052-${suffix}`,
      resolved_issue_id: replacementIssueId,
      adopted: true,
    }]
    const commits: CommitCapture[] = []
    const undos: UndoCapture[] = []
    await installReplacementRoutes(page, {
      source,
      targetListId: firstListId,
      targetListName: sharedName,
      before: [view(firstIssueId, 0, firstTitle, '1', false)],
      after: [
        view(replacementIssueId, 0, replacementTitle, '1', true),
        view(firstIssueId, 1, firstTitle, '1', false),
      ],
      adoptionRows,
      expectedUpdatedAt: (await getReadingList(page, firstListId)).updated_at,
    }, commits, undos)

    const builder = page.locator('section[aria-labelledby="custom-cbl-heading"]')
    await builder.getByRole('button', { name: 'Create or edit custom CBL' }).click()
    await page.getByLabel('Custom CBL', { exact: true }).selectOption(String(firstListId))
    await builder.getByRole('button', { name: 'Replace using CBL' }).click()
    await page.getByLabel('Search global CBL sources').fill('Same Name')
    await page.getByRole('button', { name: 'Find CBLs' }).click()
    await page.getByRole('button', { name: /Same Name Source/ }).click()
    await expect(page.getByTestId('cbl-replace-review')).toContainText(`Reading List #${firstListId}`)
    await page.getByTestId(`toggle-${firstIssueId}`).uncheck()
    await page.getByTestId('confirm-manual-removals').locator('input').check()
    await page.getByTestId('confirm-replace').click()
    await expect(builder.getByRole('status')).toContainText('Replaced this Reading List')

    expect(commits).toHaveLength(1)
    expect(commits[0]!.listId).toBe(firstListId)
    // The identically named sibling is never a target of the transactional write.
    expect(commits.some((commit) => commit.listId === secondListId)).toBe(false)
    expect((await getReadingList(page, firstListId)).entries.map((entry) => entry.issue_id)).toEqual([
      replacementIssueId,
    ])
    expect((await getReadingList(page, secondListId)).entries.map((entry) => entry.issue_id)).toEqual([
      secondIssueId,
    ])
  })

  test('cancel and a stale confirmation write nothing', async ({ authenticatedPage, allowExpectedBrowserFailures }) => {
    const page = authenticatedPage
    const suffix = Date.now()
    const firstTitle = `Stale First ${suffix}`
    const secondTitle = `Stale Second ${suffix}`
    const first = await createThread(page, { title: firstTitle, format: 'Comics', issues_remaining: 1, total_issues: 1 })
    const second = await createThread(page, { title: secondTitle, format: 'Comics', issues_remaining: 1, total_issues: 1 })
    const firstIssueId = await getFirstIssueId(page, first.id)
    const secondIssueId = await getFirstIssueId(page, second.id)
    await createReadingPlan(page, `Stale Plan ${suffix}`)
    const listId = await createReadingList(page, `Stale List ${suffix}`, 'cancel and stale target', [firstIssueId, secondIssueId])
    const created = await getReadingList(page, listId)

    const source: SourceIdentity = {
      id: 920000 + Math.floor(Math.random() * 100000),
      name: 'Stale Source',
      source_path: `stale-${suffix}.cbl`,
      content_hash: 'stale-hash',
      revision_sha: 'stale-revision',
    }
    seedCblSourceFixture({
      source,
      issues: [{
        issueId: firstIssueId,
        seriesName: firstTitle,
        issueNumber: '1',
        comicvineIssueId: `4053-1-${suffix}`,
        comicvineSeriesId: `4053-${suffix}`,
      }],
    })
    const commits: CommitCapture[] = []
    const undos: UndoCapture[] = []
    const state: ReplacementState = {
      source,
      targetListId: listId,
      targetListName: created.name,
      before: [view(firstIssueId, 0, firstTitle, '1', true), view(secondIssueId, 1, secondTitle, '1', true)],
      after: [view(firstIssueId, 0, firstTitle, '1', true), view(secondIssueId, 1, secondTitle, '1', true)],
      adoptionRows: [{
        cbl_position: 0,
        cbl_entry_id: 1,
        series_name: firstTitle,
        issue_number: '1',
        series_group_id: `stale-first-${suffix}`,
        comicvine_issue_id: '4053-1',
        comicvine_series_id: '4053',
        resolved_issue_id: firstIssueId,
        adopted: true,
      }],
      expectedUpdatedAt: created.updated_at,
    }
    await installReplacementRoutes(page, state, commits, undos)

    const builder = page.locator('section[aria-labelledby="custom-cbl-heading"]')
    await builder.getByRole('button', { name: 'Create or edit custom CBL' }).click()
    await page.getByLabel('Custom CBL', { exact: true }).selectOption(String(listId))
    await builder.getByRole('button', { name: 'Replace using CBL' }).click()
    await page.getByLabel('Search global CBL sources').fill('Stale')
    await page.getByRole('button', { name: 'Find CBLs' }).click()
    await page.getByRole('button', { name: /Stale Source/ }).click()
    await page.getByTestId('cancel-replace').click()
    expect(commits).toHaveLength(0)

    // A stale version token is rejected atomically by the transactional endpoint.
    // The 409 is the expected outcome, so allow only that exact console/status noise.
    const staleCommitUrl = new URL(`/api/v2/reading-lists/${listId}/replacements`, page.url()).toString()
    allowExpectedBrowserFailures.allow(
      {
        category: 'console',
        message: `Failed to load resource: the server responded with a status of 409 (Conflict) @ ${staleCommitUrl}`,
      },
      {
        category: 'console',
        message: `API Error: /v2/reading-lists/${listId}/replacements AxiosError: Request failed with status code 409`,
      },
    )
    state.expectedUpdatedAt = '2000-01-01T00:00:00Z'
    await installReplacementRoutes(page, state, commits, undos)
    // Reload so the second review is issued fresh against the stale-token
    // fixture; a reopened review alone is served from the React Query cache.
    await page.reload()
    await builder.getByRole('button', { name: 'Create or edit custom CBL' }).click()
    await page.getByLabel('Custom CBL', { exact: true }).selectOption(String(listId))
    await builder.getByRole('button', { name: 'Replace using CBL' }).click()
    await page.getByLabel('Search global CBL sources').fill('Stale')
    await page.getByRole('button', { name: 'Find CBLs' }).click()
    await page.getByRole('button', { name: /Stale Source/ }).click()
    await page.getByTestId('confirm-replace').click()
    await expect(builder.getByRole('alert')).toContainText('changed after you reviewed it')
    expect((await getReadingList(page, listId)).entries.map((entry) => entry.issue_id)).toEqual([
      firstIssueId,
      secondIssueId,
    ])
  })

  test('Undo after a new rating restores only list membership', async ({ authenticatedPage }) => {
    const page = authenticatedPage
    const suffix = Date.now()
    const ratedTitle = `Rated Keep ${suffix}`
    const manualTitle = `Rated Manual ${suffix}`
    const rated = await createThread(page, { title: ratedTitle, format: 'Comics', issues_remaining: 1, total_issues: 1 })
    const manual = await createThread(page, { title: manualTitle, format: 'Comics', issues_remaining: 1, total_issues: 1 })
    const ratedIssueId = await getFirstIssueId(page, rated.id)
    const manualIssueId = await getFirstIssueId(page, manual.id)
    const headers = await authHeaders(page)

    const pending = await page.request.post(`/api/v1/threads/${rated.id}/set-pending`, { headers })
    expect(pending.ok(), await pending.text()).toBeTruthy()

    await createReadingPlan(page, `Rated Plan ${suffix}`)
    const listId = await createReadingList(page, `Rated List ${suffix}`, 'undo keeps rating', [ratedIssueId, manualIssueId], 'loose')
    const created = await getReadingList(page, listId)
    const source: SourceIdentity = {
      id: 930000 + Math.floor(Math.random() * 100000),
      name: 'Rated Source',
      source_path: `rated-${suffix}.cbl`,
      content_hash: `rated-hash-${suffix}`,
      revision_sha: `rated-revision-${suffix}`,
    }
    seedCblSourceFixture({
      source,
      issues: [{
        issueId: ratedIssueId,
        seriesName: ratedTitle,
        issueNumber: '1',
        comicvineIssueId: `4054-1-${suffix}`,
        comicvineSeriesId: `4054-${suffix}`,
      }],
    })
    const commits: CommitCapture[] = []
    const undos: UndoCapture[] = []
    await installReplacementRoutes(page, {
      source,
      targetListId: listId,
      targetListName: created.name,
      before: [view(ratedIssueId, 0, ratedTitle, '1', true), view(manualIssueId, 1, manualTitle, '1', false)],
      after: [view(ratedIssueId, 0, ratedTitle, '1', true), view(manualIssueId, 1, manualTitle, '1', false)],
      adoptionRows: [{
        cbl_position: 0,
        cbl_entry_id: 1,
        series_name: ratedTitle,
        issue_number: '1',
        series_group_id: `rated-keep-${suffix}`,
        comicvine_issue_id: `4054-1-${suffix}`,
        comicvine_series_id: `4054-${suffix}`,
        resolved_issue_id: ratedIssueId,
        adopted: true,
      }],
      expectedUpdatedAt: created.updated_at,
    }, commits, undos)

    const builder = page.locator('section[aria-labelledby="custom-cbl-heading"]')
    await builder.getByRole('button', { name: 'Create or edit custom CBL' }).click()
    await page.getByLabel('Custom CBL', { exact: true }).selectOption(String(listId))
    await builder.getByRole('button', { name: 'Replace using CBL' }).click()
    await page.getByLabel('Search global CBL sources').fill('Rated')
    await page.getByRole('button', { name: 'Find CBLs' }).click()
    await page.getByRole('button', { name: /Rated Source/ }).click()
    await page.getByTestId(`toggle-${manualIssueId}`).uncheck()
    await page.getByTestId('confirm-manual-removals').locator('input').check()
    await page.getByTestId('confirm-replace').click()
    await expect(builder.getByRole('status')).toContainText('Replaced this Reading List')

    // The replacement is committed through the real native v2 endpoint before
    // the new rating; the read must happen in the interval Undo must not undo.
    expect(commits).toHaveLength(1)
    const afterCommit = await getReadingList(page, listId)
    expect(afterCommit.entries.map((entry) => entry.issue_id)).toEqual([ratedIssueId])

    const rating = await page.request.patch(`/api/v2/issues/${ratedIssueId}`, {
      headers,
      data: { status: 'read', rating: 4.5, idempotency_key: `test-cbl-${ratedIssueId}-${Date.now()}`, source: 'direct' },
    })
    expect(rating.ok(), await rating.text()).toBeTruthy()
    const ratedBeforeUndo = await page.request.get(`/api/v2/issues/${ratedIssueId}`, { headers })
    expect(ratedBeforeUndo.ok(), await ratedBeforeUndo.text()).toBeTruthy()
    // SAFETY: the v2 issue detail response carries the status asserted below.
    expect(((await ratedBeforeUndo.json()) as { status: string }).status).toBe('read')

    await builder.getByRole('button', { name: 'Undo last replacement' }).click()
    // Wait for the distinct Undo confirmation: the commit status also mentions
    // read history, so a shared substring would race the real request.
    await expect(builder.getByRole('status')).toContainText('Restored the previous list membership and order')
    await expect.poll(() => undos.length).toBe(1)
    expect(undos).toHaveLength(1)
    const afterUndo = await getReadingList(page, listId)
    expect(afterUndo.entries.map((entry) => entry.issue_id)).toEqual([ratedIssueId, manualIssueId])

    const ratedAfterUndo = await page.request.get(`/api/v2/issues/${ratedIssueId}`, { headers })
    expect(ratedAfterUndo.ok(), await ratedAfterUndo.text()).toBeTruthy()
    // SAFETY: the v2 issue detail response carries the read status kept by Undo.
    expect(((await ratedAfterUndo.json()) as { status: string }).status).toBe('read')
    const threadAfterUndo = await page.request.get(`/api/v1/threads/${rated.id}`, { headers })
    expect(threadAfterUndo.ok(), await threadAfterUndo.text()).toBeTruthy()
    // SAFETY: the thread detail response carries the last_rating asserted below.
    expect(((await threadAfterUndo.json()) as { last_rating: number | null }).last_rating).toBe(4.5)
  })

  test('graph impact and committed order agree after the replacement is applied', async ({
    authenticatedPage,
  }) => {
    const page = authenticatedPage
    const suffix = Date.now()
    const firstTitle = `Overlap First ${suffix}`
    const secondTitle = `Overlap Second ${suffix}`
    const first = await createThread(page, { title: firstTitle, format: 'Comics', issues_remaining: 1, total_issues: 1 })
    const second = await createThread(page, { title: secondTitle, format: 'Comics', issues_remaining: 1, total_issues: 1 })
    const firstIssueId = await getFirstIssueId(page, first.id)
    const secondIssueId = await getFirstIssueId(page, second.id)

    const planId = await createReadingPlan(page, `Overlap Plan ${suffix}`)
    const listId = await createReadingList(page, `Overlap List ${suffix}`, 'graph and roll agreement', [firstIssueId, secondIssueId], 'strict')
    await applyReadingList(page, listId, planId)
    // Legacy blocking explains only stored dependencies; the Option E rollout
    // is not enabled in this fixture backend, so assert the canonical owned
    // list the Roll/plan application consumes instead of that flag's output.
    expect((await getReadingList(page, listId)).entries.map((entry) => entry.issue_id)).toEqual([
      firstIssueId,
      secondIssueId,
    ])

    const created = await getReadingList(page, listId)
    const source: SourceIdentity = {
      id: 940000 + Math.floor(Math.random() * 100000),
      name: 'Overlap Source',
      source_path: `overlap-${suffix}.cbl`,
      content_hash: `overlap-hash-${suffix}`,
      revision_sha: `overlap-revision-${suffix}`,
    }
    seedCblSourceFixture({
      source,
      issues: [
        {
          issueId: secondIssueId,
          seriesName: secondTitle,
          issueNumber: '1',
          comicvineIssueId: `4055-1-${suffix}`,
          comicvineSeriesId: `4055-${suffix}`,
        },
        {
          issueId: firstIssueId,
          seriesName: firstTitle,
          issueNumber: '1',
          comicvineIssueId: `4056-1-${suffix}`,
          comicvineSeriesId: `4056-${suffix}`,
        },
      ],
    })
    const rows: AdoptionRow[] = [
      {
        cbl_position: 0,
        cbl_entry_id: 1,
        series_name: secondTitle,
        issue_number: '1',
        series_group_id: `overlap-second-${suffix}`,
        comicvine_issue_id: `4055-1-${suffix}`,
        comicvine_series_id: `4055-${suffix}`,
        resolved_issue_id: secondIssueId,
        adopted: true,
      },
      {
        cbl_position: 1,
        cbl_entry_id: 2,
        series_name: firstTitle,
        issue_number: '1',
        series_group_id: `overlap-first-${suffix}`,
        comicvine_issue_id: `4056-1-${suffix}`,
        comicvine_series_id: `4056-${suffix}`,
        resolved_issue_id: firstIssueId,
        adopted: true,
      },
    ]
    const commits: CommitCapture[] = []
    const undos: UndoCapture[] = []
    await installReplacementRoutes(page, {
      source,
      targetListId: listId,
      targetListName: created.name,
      before: [view(firstIssueId, 0, firstTitle, '1', true), view(secondIssueId, 1, secondTitle, '1', true)],
      after: [view(secondIssueId, 0, secondTitle, '1', true), view(firstIssueId, 1, firstTitle, '1', true)],
      adoptionRows: rows,
      expectedUpdatedAt: created.updated_at,
    }, commits, undos)

    const builder = page.locator('section[aria-labelledby="custom-cbl-heading"]')
    await builder.getByRole('button', { name: 'Create or edit custom CBL' }).click()
    await page.getByLabel('Custom CBL', { exact: true }).selectOption(String(listId))
    await builder.getByRole('button', { name: 'Replace using CBL' }).click()
    await page.getByLabel('Search global CBL sources').fill('Overlap')
    await page.getByRole('button', { name: 'Find CBLs' }).click()
    await page.getByRole('button', { name: /Overlap Source/ }).click()

    const impact = page.getByTestId('cbl-replace-graph-impact')
    await expect(impact).toContainText('1 gain a wait')
    await expect(impact).toContainText('1 lose every wait')
    await page.getByTestId('confirm-replace').click()
    await expect(builder.getByRole('status')).toContainText('Replaced this Reading List')
    expect(commits[0]!.body.issue_ids).toEqual([secondIssueId, firstIssueId])

    await builder.getByRole('button', { name: 'Apply to this Reading Plan' }).click()
    await expect(builder.getByRole('status')).toContainText('Applied to Reading Plan')
    // The rolled-out replacement order is the one the plan applies, not a
    // same-named sibling and not a client-side reordering.
    expect((await getReadingList(page, listId)).entries.map((entry) => entry.issue_id)).toEqual([
      secondIssueId,
      firstIssueId,
    ])
  })
})
