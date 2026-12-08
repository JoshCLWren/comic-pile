import { execFile } from 'node:child_process'
import { promisify } from 'node:util'
import { test, expect } from './fixtures'
import type { Page } from '@playwright/test'
import type {
  ReadingListPredecessorChange,
  ReplacementCommitPayload,
  ReplacementCommitResult,
} from '../services/api-custom-cbl'
import { authHeaders, createThread } from './helpers'
import { dropSavedEntryAndConfirm, offerThreadAsPending } from './pendingOffer'

const execFileAsync = promisify(execFile)
let suffixCounter = 0

function uniqueSuffix(): string {
  suffixCounter += 1
  return `${Date.now()}-${test.info().workerIndex}-${test.info().retry}-${suffixCounter}`
}

function sqlLiteral(value: string): string {
  return `'${value.replaceAll("'", "''")}'`
}

/** Only the disposable databases used by the repository's browser lanes are writable. */
function browserTestDatabaseUrl(): string {
  const port = process.env.E2E_POSTGRES_PUBLISH ?? '5437'
  const configured = process.env.RUST_ROLL_DATABASE_URL
    ?? `postgresql://postgres:postgres@127.0.0.1:${port}/comic_pile_test`
  const parsed = new URL(configured)
  expect(['localhost', '127.0.0.1', '::1']).toContain(parsed.hostname)
  expect(['comic_pile_test', 'comic_pile_e2e_regression']).toContain(parsed.pathname.slice(1))
  return configured
}

async function runBrowserTestSql(sql: string): Promise<string> {
  const { stdout } = await execFileAsync('psql', [
    browserTestDatabaseUrl(), '--no-psqlrc', '--set=ON_ERROR_STOP=1',
    '--tuples-only', '--no-align', '--command', sql,
  ], { encoding: 'utf8', timeout: 15000, maxBuffer: 1024 * 1024 })
  return stdout.trim()
}

type CreatedIssue = { threadId: number; issueId: number }
type SourceSeed = CreatedIssue & { seriesName: string }

async function createIssue(page: Page, title: string): Promise<CreatedIssue> {
  const thread = await createThread(page, { title, issues_remaining: 1, total_issues: 1 })
  const headers = await authHeaders(page)
  const response = await page.request.get(`/api/v2/threads/${thread.id}/issues`, { headers })
  expect(response.ok(), await response.text()).toBeTruthy()
  // SAFETY: the test reads only the issue collection and canonical IDs it created above.
  const data = await response.json() as { issues: Array<{ id: number }> }
  expect(data.issues).toHaveLength(1)
  return { threadId: thread.id, issueId: data.issues[0].id }
}

/**
 * Seed a globally shared CBL and confirmed Comic Vine mappings for issues that
 * this test created through the real API. Sequence-owned IDs avoid collisions
 * between parallel browser workers; no production or non-test DSN is accepted.
 */
async function seedReplacementSource(
  name: string,
  suffix: string,
  entries: SourceSeed[],
): Promise<number> {
  expect(entries.length).toBeGreaterThan(0)
  const values = entries.map((entry, index) => [
    `(${index}, ${entry.issueId}, ${entry.threadId}, ${sqlLiteral(entry.seriesName)}, '1')`,
  ]).join(',')
  const revision = sqlLiteral(`rev-${suffix}`)
  const output = await runBrowserTestSql(`
    WITH source AS (
      INSERT INTO cbl_sources (repository, revision_sha, synced_at, created_at, updated_at)
      VALUES ('e2e/shared-cbls', ${revision}, NOW(), NOW(), NOW()) RETURNING id
    ), list AS (
      INSERT INTO cbl_source_lists
        (source_id, source_path, name, declared_issue_count, content_hash,
         revision_sha, active, created_at, updated_at)
      SELECT id, ${sqlLiteral(`e2e/${suffix}.cbl`)}, ${sqlLiteral(name)}, ${entries.length},
             ${sqlLiteral(`hash-${suffix}`)}, ${revision}, TRUE, NOW(), NOW()
      FROM source RETURNING id
    ), seed(position, issue_id, thread_id, series_name, issue_number) AS (
      VALUES ${values}
    ), issue_identities AS (
      INSERT INTO external_identities
        (provider, entity_type, external_id, metadata_json, created_at, updated_at)
      SELECT 'comicvine', 'issue',
             ${sqlLiteral(`e2e-issue-${suffix}-`)} || issue_id::text,
             '{}'::json, NOW(), NOW()
      FROM seed RETURNING id, external_id
    ), series_identities AS (
      INSERT INTO external_identities
        (provider, entity_type, external_id, metadata_json, created_at, updated_at)
      SELECT 'comicvine', 'series',
             ${sqlLiteral(`e2e-series-${suffix}-`)} || position::text,
             '{}'::json, NOW(), NOW()
      FROM seed RETURNING id, external_id
    ), mapped AS (
      SELECT seed.*, ii.id AS issue_identity_id, si.id AS series_identity_id
      FROM seed
      JOIN issue_identities ii ON ii.external_id =
        ${sqlLiteral(`e2e-issue-${suffix}-`)} || seed.issue_id::text
      JOIN series_identities si ON si.external_id =
        ${sqlLiteral(`e2e-series-${suffix}-`)} || seed.position::text
    ), entry_writes AS (
      INSERT INTO cbl_source_entries
        (list_id, position, series_name, issue_number, external_issue_identity_id,
         external_series_identity_id, created_at)
      SELECT list.id, mapped.position, mapped.series_name, mapped.issue_number,
             mapped.issue_identity_id, mapped.series_identity_id, NOW()
      FROM mapped CROSS JOIN list
    ), issue_mapping_writes AS (
      INSERT INTO issue_external_identity_mappings
        (issue_id, external_identity_id, status, evidence_source, evidence_json,
         created_at, updated_at)
      SELECT issue_id, issue_identity_id, 'confirmed', 'e2e', '{}'::json, NOW(), NOW()
      FROM mapped
    ), thread_mapping_writes AS (
      INSERT INTO thread_external_series_mappings
        (thread_id, external_identity_id, status, evidence_source, created_at, updated_at)
      SELECT thread_id, series_identity_id, 'confirmed', 'e2e', NOW(), NOW() FROM mapped
    )
    SELECT id FROM list;
  `)
  const sourceListId = Number(output)
  expect(Number.isInteger(sourceListId) && sourceListId > 0).toBeTruthy()
  return sourceListId
}

async function makeSourceStale(sourceListId: number, suffix: string): Promise<void> {
  await runBrowserTestSql(`
    UPDATE cbl_source_lists
    SET content_hash = ${sqlLiteral(`stale-hash-${suffix}`)},
        revision_sha = ${sqlLiteral(`stale-revision-${suffix}`)}, updated_at = NOW()
    WHERE id = ${sourceListId};
  `)
}

type ReadingListResponse = {
  id: number
  name: string
  description: string | null
  mode: string
  updated_at: string
  entries: Array<{ issue_id: number; position: number }>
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
      name, description, mode, issue_ids: issueIds,
      entry_intents: Object.fromEntries(
        issueIds.map((issueId) => [issueId, { gate: 'none', skipped: false }]),
      ),
      checkpoint_issue_ids: [],
    },
  })
  expect(response.ok(), await response.text()).toBeTruthy()
  // SAFETY: the create response supplies the exact owned list ID used by later URL paths.
  return (await response.json() as { id: number }).id
}

async function getReadingList(page: Page, listId: number): Promise<ReadingListResponse> {
  const headers = await authHeaders(page)
  const response = await page.request.get(`/api/v2/reading-lists/${listId}`, { headers })
  expect(response.ok(), await response.text()).toBeTruthy()
  // SAFETY: the test reads only the list fields asserted by these scenarios.
  return await response.json() as ReadingListResponse
}

async function expectListIssueIds(page: Page, listId: number, issueIds: number[]): Promise<void> {
  const list = await getReadingList(page, listId)
  expect(list.entries.map((entry) => entry.issue_id)).toEqual(issueIds)
}

async function selectOwnedList(page: Page, listId: number) {
  const builder = page.locator('section[aria-labelledby="custom-cbl-heading"]')
  await builder.getByRole('button', { name: 'Create or edit custom CBL' }).click()
  const select = page.getByLabel('Custom CBL', { exact: true })
  await select.selectOption(String(listId))
  await expect(select).toHaveValue(String(listId))
  return builder
}

async function openReplacementReview(page: Page, sourceName: string): Promise<void> {
  const builder = page.locator('section[aria-labelledby="custom-cbl-heading"]')
  await builder.getByRole('button', { name: 'Replace using CBL' }).click()
  await page.getByLabel('Search global CBL sources').fill(sourceName)
  await page.getByRole('button', { name: 'Find CBLs' }).click()
  await page.getByRole('button', { name: sourceName }).click()
  await expect(page.getByTestId('cbl-replace-review')).toBeVisible()
}

async function applyReadingList(page: Page, listId: number, planName: string): Promise<void> {
  const headers = await authHeaders(page)
  const plans = await page.request.get('/api/v2/continuity-plans/', { headers })
  expect(plans.ok(), await plans.text()).toBeTruthy()
  // SAFETY: the test locates only the plan it created by its unique name.
  const body = await plans.json() as { plans?: Array<{ id: number; name: string }> }
  const planId = body.plans?.find((plan) => plan.name === planName)?.id
  expect(planId).toBeDefined()
  const response = await page.request.post(
    `/api/v2/reading-lists/${listId}/reading-plans/${planId}/applications`,
    { headers, data: { lane_id: null } },
  )
  expect(response.ok(), await response.text()).toBeTruthy()
}

async function isThreadBlocked(page: Page, threadId: number): Promise<boolean> {
  const headers = await authHeaders(page)
  const response = await page.request.get(`/api/v2/threads/${threadId}/eligibility`, { headers })
  expect(response.ok(), await response.text()).toBeTruthy()
  // SAFETY: the test reads only the blocking projection compared with the review.
  return (await response.json() as { is_blocked: boolean }).is_blocked
}

async function saveOverlapChoice(
  page: Page,
  listId: number,
  continuingVolumeId: string,
  waitingVolumeId: string,
): Promise<void> {
  const headers = await authHeaders(page)
  const path = `/api/v2/reading-lists/${listId}/overlap-decisions`
  const current = await page.request.get(path, { headers })
  expect(current.ok(), await current.text()).toBeTruthy()
  // SAFETY: the endpoint's version token is required for the following guarded write.
  const currentBody = await current.json() as { updated_at: string }
  const saved = await page.request.put(path, {
    headers,
    data: {
      continuing_volume_id: continuingVolumeId,
      waiting_volume_id: waitingVolumeId,
      expected_updated_at: currentBody.updated_at,
    },
  })
  expect(saved.ok(), await saved.text()).toBeTruthy()
}

async function expectOverlapChoice(
  page: Page,
  listId: number,
  continuingVolumeId: string,
  waitingVolumeId: string,
): Promise<void> {
  const headers = await authHeaders(page)
  const response = await page.request.get(`/api/v2/reading-lists/${listId}/overlap-decisions`, { headers })
  expect(response.ok(), await response.text()).toBeTruthy()
  // SAFETY: the test compares only the saved choice's two stable volume IDs.
  const body = await response.json() as {
    decisions: Array<{ continuing_volume_id: string; waiting_volume_id: string }>
  }
  expect(body.decisions).toHaveLength(1)
  expect(body.decisions[0]).toMatchObject({
    continuing_volume_id: continuingVolumeId,
    waiting_volume_id: waitingVolumeId,
  })
}

/** #4027: real global sources and real v2 replacement preview/commit/Undo. */
test.describe('CBL replacement review', () => {
  test('replaces one owned Reading List and undoes list membership only', async ({
    authenticatedPage,
  }) => {
    const page = authenticatedPage
    const suffix = uniqueSuffix()
    const first = await createIssue(page, `Replace First ${suffix}`)
    const removed = await createIssue(page, `Replace Removed ${suffix}`)
    const manual = await createIssue(page, `Replace Manual ${suffix}`)
    const sourceName = `Replace Review Source ${suffix}`
    await createReadingPlan(page, `Replace Review Plan ${suffix}`)

    const builder = page.locator('section[aria-labelledby="custom-cbl-heading"]')
    await builder.getByRole('button', { name: 'Create or edit custom CBL' }).click()
    await page.getByLabel('New custom CBL name').fill(`Replace Review List ${suffix}`)
    await page.getByRole('button', { name: 'Create' }).click()
    for (const title of [`Replace First ${suffix}`, `Replace Removed ${suffix}`, `Replace Manual ${suffix}`]) {
      await page.getByLabel('Search issues for custom CBL').fill(title)
      await page.getByRole('button', { name: 'Find issues' }).click()
      await page.getByRole('button', { name: new RegExp(`${title} #1`) }).click()
    }
    await page.getByRole('button', { name: 'Save custom CBL' }).click()
    await expect(builder.getByRole('status')).toContainText('Custom CBL saved.')
    const selectedListId = await page.getByLabel('Custom CBL', { exact: true }).inputValue()
    const listId = Number(selectedListId)
    expect(listId).toBeGreaterThan(0)
    await seedReplacementSource(sourceName, suffix, [
      { ...first, seriesName: `Replace First ${suffix}` },
      { ...removed, seriesName: `Replace Removed ${suffix}` },
    ])

    const requests: string[] = []
    page.on('request', (request) => {
      const path = new URL(request.url()).pathname
      if (path.startsWith(`/api/v2/reading-lists/${listId}`)) {
        requests.push(`${request.method()} ${path}`)
      }
    })
    await openReplacementReview(page, sourceName)
    const review = page.getByTestId('cbl-replace-review')
    await expect(review.getByTestId(`before-${first.issueId}`)).toContainText(`${first.issueId}`)
    await expect(review.getByTestId(`after-${removed.issueId}`)).toContainText(`${removed.issueId}`)
    await expect(review.getByTestId(`manual-${manual.issueId}`)).toBeVisible()
    await expect(review.getByTestId(`saved-${first.issueId}`)).toBeVisible()
    await expect(review.getByTestId('cbl-replace-graph-impact')).toContainText('Waits-on links')

    await review.getByTestId(`toggle-${removed.issueId}`).uncheck()
    await review.getByTestId('confirm-replace').click()
    await expect(builder.getByRole('status')).toContainText('Replaced this Reading List')
    await expectListIssueIds(page, listId, [first.issueId, manual.issueId])

    await builder.getByRole('button', { name: 'Undo last save' }).click()
    await expect(builder.getByRole('status')).toContainText('Read history and ratings were not changed')
    await expect(page.getByLabel('Custom CBL', { exact: true })).toHaveValue(selectedListId)
    await expectListIssueIds(page, listId, [first.issueId, removed.issueId, manual.issueId])
    expect(requests).toEqual(expect.arrayContaining([
      `POST /api/v2/reading-lists/${listId}/replacements:preview`,
      `POST /api/v2/reading-lists/${listId}/replacements`,
      `POST /api/v2/reading-lists/${listId}/replacements:undo`,
    ]))
    expect(requests).not.toContain(`PUT /api/v2/reading-lists/${listId}`)
  })

  test('replaces one of two identically named Reading Lists without changing the other', async ({
    authenticatedPage,
  }) => {
    const page = authenticatedPage
    const suffix = uniqueSuffix()
    const first = await createIssue(page, `Same Name First ${suffix}`)
    const second = await createIssue(page, `Same Name Second ${suffix}`)
    const replacement = await createIssue(page, `Same Name Replacement ${suffix}`)
    const sharedName = `Same Name List ${suffix}`
    const sourceName = `Same Name Source ${suffix}`
    await createReadingPlan(page, `Same Name Plan ${suffix}`)
    const firstListId = await createReadingList(page, sharedName, 'first owned list', [first.issueId])
    const secondListId = await createReadingList(page, sharedName, 'second owned list', [second.issueId])
    expect(firstListId).not.toBe(secondListId)
    await seedReplacementSource(sourceName, suffix, [
      { ...replacement, seriesName: `Same Name Replacement ${suffix}` },
    ])

    const builder = await selectOwnedList(page, firstListId)
    let commitCount = 0
    page.on('request', (request) => {
      if (request.method() === 'POST'
        && new URL(request.url()).pathname === `/api/v2/reading-lists/${firstListId}/replacements`) {
        commitCount += 1
      }
    })
    await openReplacementReview(page, sourceName)
    await dropSavedEntryAndConfirm(page, first.issueId)
    await page.getByTestId('confirm-replace').click()
    await expect(builder.getByRole('status')).toContainText('Replaced this Reading List')
    await expectListIssueIds(page, firstListId, [replacement.issueId])
    await expectListIssueIds(page, secondListId, [second.issueId])
    expect((await getReadingList(page, secondListId)).name).toBe(sharedName)
    expect(commitCount).toBe(1)

    await openReplacementReview(page, sourceName)
    const review = page.getByTestId('cbl-replace-review')
    await expect(review).toContainText(`Reading List #${firstListId}`)
    await expect(review.getByTestId(`before-${replacement.issueId}`)).toBeVisible()
    await page.getByTestId('cancel-replace').click()
    await expectListIssueIds(page, firstListId, [replacement.issueId])
    await expectListIssueIds(page, secondListId, [second.issueId])
    expect(commitCount).toBe(1)
  })

  test('cancel and stale list/source confirmations leave the owned list untouched', async ({
    authenticatedPage, allowExpectedBrowserFailures,
  }) => {
    const page = authenticatedPage
    const suffix = uniqueSuffix()
    const first = await createIssue(page, `Stale First ${suffix}`)
    const second = await createIssue(page, `Stale Second ${suffix}`)
    const sourceName = `Stale Source ${suffix}`
    await createReadingPlan(page, `Stale Plan ${suffix}`)
    const listId = await createReadingList(
      page, `Stale List ${suffix}`, 'cancel and stale target', [first.issueId, second.issueId],
    )
    const sourceListId = await seedReplacementSource(sourceName, suffix, [
      { ...first, seriesName: `Stale First ${suffix}` },
    ])
    allowExpectedBrowserFailures.allow(
      { category: 'console', message: 'status of 409 (Conflict)' },
      { category: 'console', message: 'AxiosError: Request failed with status code 409' },
    )

    const builder = await selectOwnedList(page, listId)
    await openReplacementReview(page, sourceName)
    await page.getByTestId('cancel-replace').click()
    await expectListIssueIds(page, listId, [first.issueId, second.issueId])

    await openReplacementReview(page, sourceName)
    const headers = await authHeaders(page)
    const changeRequest = {
      name: `Stale List ${suffix}`, description: 'cancel and stale target', mode: 'strict',
      issue_ids: [first.issueId],
      entry_intents: { [first.issueId]: { gate: 'none', skipped: false } },
      checkpoint_issue_ids: [],
    }
    const previewChange = await page.request.put(`/api/v2/reading-lists/${listId}`, {
      headers, data: changeRequest,
    })
    expect(previewChange.status(), await previewChange.text()).toBe(409)
    // SAFETY: predecessor changes returned by the server are reviewed before resubmission.
    const confirmation = await previewChange.json() as {
      detail: { code: string; predecessor_changes: ReadingListPredecessorChange[] }
    }
    expect(confirmation.detail.code).toBe('reading_list_predecessor_confirmation_required')
    expect(confirmation.detail.predecessor_changes).toHaveLength(1)
    const changed = await page.request.put(`/api/v2/reading-lists/${listId}`, {
      headers,
      data: {
        ...changeRequest,
        confirmed_predecessor_changes: confirmation.detail.predecessor_changes,
      },
    })
    expect(changed.ok(), await changed.text()).toBeTruthy()
    await page.getByTestId('confirm-replace').click()
    await expect(builder.getByRole('alert')).toContainText('changed after you reviewed it')
    await expectListIssueIds(page, listId, [first.issueId])

    await page.reload({ waitUntil: 'domcontentloaded' })
    await selectOwnedList(page, listId)
    await openReplacementReview(page, sourceName)
    await makeSourceStale(sourceListId, suffix)
    await page.getByTestId('confirm-replace').click()
    await expect(builder.getByRole('alert')).toContainText('CBL source changed after you reviewed it')
    await expectListIssueIds(page, listId, [first.issueId])
  })

  test('Undo after a new rating preserves read history, rating, and exact editor', async ({
    authenticatedPage,
  }) => {
    const page = authenticatedPage
    const suffix = uniqueSuffix()
    const rated = await createIssue(page, `Rated Keep ${suffix}`)
    const manual = await createIssue(page, `Rated Manual ${suffix}`)
    const sourceName = `Rated Source ${suffix}`
    const headers = await authHeaders(page)
    await createReadingPlan(page, `Rated Plan ${suffix}`)
    const listId = await createReadingList(
      page, `Rated List ${suffix}`, 'undo keeps rating', [rated.issueId, manual.issueId], 'loose',
    )
    await seedReplacementSource(sourceName, suffix, [
      { ...rated, seriesName: `Rated Keep ${suffix}` },
    ])

    const builder = await selectOwnedList(page, listId)
    await openReplacementReview(page, sourceName)
    await dropSavedEntryAndConfirm(page, manual.issueId)
    await page.getByTestId('confirm-replace').click()
    await expect(builder.getByRole('status')).toContainText('Replaced this Reading List')
    await expectListIssueIds(page, listId, [rated.issueId])

    await offerThreadAsPending(page, rated.threadId)
    const rating = await page.request.patch(`/api/v2/issues/${rated.issueId}`, {
      headers,
      data: {
        status: 'read', rating: 4.5,
        idempotency_key: `test-cbl-${rated.issueId}-${Date.now()}`, source: 'direct',
      },
    })
    expect(rating.ok(), await rating.text()).toBeTruthy()
    const sessionsBeforeUndo = await page.request.get('/api/v2/reading-sessions', { headers })
    expect(sessionsBeforeUndo.ok(), await sessionsBeforeUndo.text()).toBeTruthy()
    // SAFETY: the canonical collection exposes reading_sessions, not a synthetic fallback field.
    const historyBefore = await sessionsBeforeUndo.json() as {
      reading_sessions: Array<{ session_id: number; event_count: number; snapshot_count: number }>
    }

    await builder.getByRole('button', { name: 'Undo last save' }).click()
    await expect(builder.getByRole('status')).toContainText('Read history and ratings were not changed')
    await expect(page.getByLabel('Custom CBL', { exact: true })).toHaveValue(String(listId))
    await expectListIssueIds(page, listId, [rated.issueId, manual.issueId])

    const threadAfterUndo = await page.request.get(`/api/v2/threads/${rated.threadId}`, { headers })
    expect(threadAfterUndo.ok(), await threadAfterUndo.text()).toBeTruthy()
    // SAFETY: the thread detail owns the rating and latest read projection asserted here.
    const threadBody = await threadAfterUndo.json() as { last_rating: number | null }
    expect(threadBody.last_rating).toBe(4.5)
    const issuesAfterUndo = await page.request.get(`/api/v2/threads/${rated.threadId}/issues`, { headers })
    expect(issuesAfterUndo.ok(), await issuesAfterUndo.text()).toBeTruthy()
    // SAFETY: the issue was marked read after replacement and must remain read after Undo.
    const issueBody = await issuesAfterUndo.json() as { issues: Array<{ status: string }> }
    expect(issueBody.issues[0].status).toBe('read')
    const sessionsAfterUndo = await page.request.get('/api/v2/reading-sessions', { headers })
    expect(sessionsAfterUndo.ok(), await sessionsAfterUndo.text()).toBeTruthy()
    // SAFETY: compare the same canonical history projection before and after Undo.
    expect(await sessionsAfterUndo.json()).toEqual(historyBefore)
  })

  test('replacement graph impact agrees with Roll before and after Undo', async ({
    authenticatedPage,
  }) => {
    const page = authenticatedPage
    const suffix = uniqueSuffix()
    const first = await createIssue(page, `Overlap First ${suffix}`)
    const second = await createIssue(page, `Overlap Second ${suffix}`)
    const sourceName = `Overlap Source ${suffix}`
    const planName = `Overlap Plan ${suffix}`
    await createReadingPlan(page, planName)
    const listId = await createReadingList(
      page, `Overlap List ${suffix}`, 'graph and roll agreement', [first.issueId, second.issueId],
    )
    await applyReadingList(page, listId, planName)
    expect(await isThreadBlocked(page, second.threadId)).toBe(true)
    await seedReplacementSource(sourceName, suffix, [
      { ...second, seriesName: `Overlap Second ${suffix}` },
      { ...first, seriesName: `Overlap First ${suffix}` },
    ])

    const builder = await selectOwnedList(page, listId)
    await openReplacementReview(page, sourceName)
    const impact = page.getByTestId('cbl-replace-graph-impact')
    await expect(impact).toContainText('1 gain a wait')
    await expect(impact).toContainText('1 lose every wait')
    await page.getByTestId('confirm-replace').click()
    await expect(builder.getByRole('status')).toContainText('Replaced this Reading List')
    await expectListIssueIds(page, listId, [second.issueId, first.issueId])

    await builder.getByRole('button', { name: 'Apply to this Reading Plan' }).click()
    await expect(builder.getByRole('status')).toContainText('Applied to Reading Plan')
    expect(await isThreadBlocked(page, first.threadId)).toBe(true)
    expect(await isThreadBlocked(page, second.threadId)).toBe(false)

    await builder.getByRole('button', { name: 'Undo last save' }).click()
    await expect(builder.getByRole('status')).toContainText('Read history and ratings were not changed')
    await expectListIssueIds(page, listId, [first.issueId, second.issueId])
    await builder.getByRole('button', { name: 'Apply to this Reading Plan' }).click()
    await expect(builder.getByRole('status')).toContainText('Applied to Reading Plan')
    expect(await isThreadBlocked(page, first.threadId)).toBe(false)
    expect(await isThreadBlocked(page, second.threadId)).toBe(true)
  })

  test('replacement commit retry replays one snapshot without a second write', async ({
    authenticatedPage,
  }) => {
    const page = authenticatedPage
    const suffix = uniqueSuffix()
    const keep = await createIssue(page, `Retry Keep ${suffix}`)
    const remove = await createIssue(page, `Retry Remove ${suffix}`)
    const sourceName = `Retry Source ${suffix}`
    await createReadingPlan(page, `Retry Plan ${suffix}`)
    const listId = await createReadingList(
      page, `Retry List ${suffix}`, 'retry safety', [keep.issueId, remove.issueId],
    )
    await seedReplacementSource(sourceName, suffix, [
      { ...keep, seriesName: `Retry Keep ${suffix}` },
    ])

    let commitPayload: ReplacementCommitPayload | null = null
    await page.route(`**/api/v2/reading-lists/${listId}/replacements`, async (route) => {
      if (route.request().method() === 'POST') {
        // SAFETY: the browser's v2 commit body is replayed unchanged below.
        commitPayload = route.request().postDataJSON() as ReplacementCommitPayload
      }
      await route.continue()
    })
    const commitResponsePromise = page.waitForResponse((response) =>
      response.request().method() === 'POST'
      && new URL(response.url()).pathname === `/api/v2/reading-lists/${listId}/replacements`
      && response.ok())
    const builder = await selectOwnedList(page, listId)
    await openReplacementReview(page, sourceName)
    await dropSavedEntryAndConfirm(page, remove.issueId)
    await page.getByTestId('confirm-replace').click()
    const commitResponse = await commitResponsePromise
    // SAFETY: the real commit response supplies the snapshot identity compared with its retry.
    const committed = await commitResponse.json() as ReplacementCommitResult
    await expect(builder.getByRole('status')).toContainText('Replaced this Reading List')
    await expect(page.getByLabel('Custom CBL', { exact: true })).toHaveValue(String(listId))
    expect(commitPayload).not.toBeNull()

    const headers = await authHeaders(page)
    const replay = await page.request.post(`/api/v2/reading-lists/${listId}/replacements`, {
      headers, data: commitPayload,
    })
    expect(replay.ok(), await replay.text()).toBeTruthy()
    // SAFETY: the replacement API returns applied IDs, replay status, and the original snapshot ID.
    const replayBody = await replay.json() as ReplacementCommitResult
    expect(replayBody.applied_issue_ids).toEqual([keep.issueId])
    expect(replayBody.replayed).toBe(true)
    expect(replayBody.snapshot_id).toBe(committed.snapshot_id)
    await expectListIssueIds(page, listId, [keep.issueId])
    const snapshots = await runBrowserTestSql(
      `SELECT COUNT(*) FROM custom_cbl_replacement_snapshots WHERE list_id = ${listId};`,
    )
    expect(Number(snapshots)).toBe(1)
  })

  test('replacement and Undo preserve the saved overlap choice used by Roll', async ({
    authenticatedPage,
  }) => {
    const page = authenticatedPage
    const suffix = uniqueSuffix()
    const first = await createIssue(page, `Choice First ${suffix}`)
    const second = await createIssue(page, `Choice Second ${suffix}`)
    const sourceName = `Choice Source ${suffix}`
    await createReadingPlan(page, `Choice Plan ${suffix}`)
    const listId = await createReadingList(
      page, `Choice List ${suffix}`, 'saved overlap choice', [second.issueId, first.issueId], 'loose',
    )
    await seedReplacementSource(sourceName, suffix, [
      { ...first, seriesName: `Choice First ${suffix}` },
      { ...second, seriesName: `Choice Second ${suffix}` },
    ])
    const continuing = `comicvine:e2e-series-${suffix}-0`
    const waiting = `comicvine:e2e-series-${suffix}-1`
    await saveOverlapChoice(page, listId, continuing, waiting)

    const builder = await selectOwnedList(page, listId)
    await openReplacementReview(page, sourceName)
    await page.getByTestId('confirm-replace').click()
    await expect(builder.getByRole('status')).toContainText('Replaced this Reading List')
    await expectListIssueIds(page, listId, [first.issueId, second.issueId])
    await expectOverlapChoice(page, listId, continuing, waiting)

    await builder.getByRole('button', { name: 'Undo last save' }).click()
    await expect(builder.getByRole('status')).toContainText('Read history and ratings were not changed')
    await expectListIssueIds(page, listId, [second.issueId, first.issueId])
    await expectOverlapChoice(page, listId, continuing, waiting)
    await expect(page.getByLabel('Custom CBL', { exact: true })).toHaveValue(String(listId))
  })
})
