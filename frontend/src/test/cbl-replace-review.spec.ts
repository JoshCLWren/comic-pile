/**
 * #6093 browser acceptance for transactional CBL replacement.
 *
 * Every scenario runs against the real native v2 API and a disposable
 * PostgreSQL database: shared CBL sources are seeded, then the reader drives
 * the actual preview, commit and Undo endpoints through the Reading List
 * editor. No replacement response is mocked.
 */
import { test, expect } from './fixtures'
import type { Page } from '@playwright/test'
import { authHeaders, createThread, getFirstIssueId } from './helpers'
import { offerThreadAsPending } from './pendingOffer'
import {
  advanceCblSourceRevision,
  getOverlapDecisions,
  mapThreadToComicvineVolume,
  overlapDecisionIdentityPair,
  replacementSnapshotCount,
  saveOverlapChoice,
  seedCblSource,
} from './cblReplacementSeed'

type ReadingListResponse = {
  id: number
  name: string
  description: string | null
  mode: string
  updated_at: string
  entries: Array<{ issue_id: number; position: number }>
}

type ReplacementPreview = {
  target_list_id: number
  content_hash: string
  revision_sha: string
  expected_updated_at: string
  before: Array<{ issue_id: number }>
  after: Array<{ issue_id: number; manual: boolean; saved: boolean }>
  omitted_manual_issue_ids: number[]
  overlap_decisions: Array<{
    continuing_external_identity_id: number
    waiting_external_identity_id: number
  }>
}

type ReplacementCommit = {
  snapshot_id: number
  updated_at: string
  applied_issue_ids: number[]
  preserved_manual_issue_ids: number[]
  replayed: boolean
}

type ReplacementUndo = {
  snapshot_id: number
  updated_at: string
  restored_issue_ids: number[]
  replayed: boolean
}

const builderSection = (page: Page) =>
  page.locator('section[aria-labelledby="custom-cbl-heading"]')

async function openBuilder(page: Page, planName = `Builder Plan ${Date.now()}`) {
  // The builder lives on the Reading Plan detail page; open one when the test
  // has not already created a plan there.
  if (!/\/continuity-plans\/\d+/.test(page.url())) {
    await createReadingPlan(page, planName)
  }
  const builder = builderSection(page)
  await builder.getByRole('button', { name: 'Create or edit custom CBL' }).click()
  return builder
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
  issueIds: number[],
  mode: 'strict' | 'loose' = 'strict',
): Promise<number> {
  const headers = await authHeaders(page)
  const response = await page.request.post('/api/v2/reading-lists', {
    headers,
    data: {
      name,
      description: `${name} description`,
      mode,
      issue_ids: issueIds,
      entry_intents: Object.fromEntries(
        issueIds.map((issueId) => [issueId, { gate: 'none', skipped: false }]),
      ),
      checkpoint_issue_ids: [],
    },
  })
  expect(response.ok(), await response.text()).toBeTruthy()
  // SAFETY: the test reads only the created list id.
  return ((await response.json()) as { id: number }).id
}

async function getReadingList(page: Page, listId: number): Promise<ReadingListResponse> {
  const headers = await authHeaders(page)
  const response = await page.request.get(`/api/v2/reading-lists/${listId}`, { headers })
  expect(response.ok(), await response.text()).toBeTruthy()
  // SAFETY: the test reads only the list fields listed in this type.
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

async function isThreadBlocked(page: Page, threadId: number): Promise<boolean> {
  const headers = await authHeaders(page)
  const response = await page.request.get(`/api/v2/threads/${threadId}/eligibility`, {
    headers,
  })
  expect(response.ok(), await response.text()).toBeTruthy()
  // SAFETY: the test reads only is_blocked from the eligibility response.
  return ((await response.json()) as { is_blocked: boolean }).is_blocked
}

async function selectReadingList(page: Page, builder: ReturnType<typeof builderSection>, listId: number) {
  await page.getByLabel('Custom CBL', { exact: true }).selectOption(String(listId))
  await expect(builder.getByRole('button', { name: 'Replace using CBL' })).toBeVisible()
}

/**
 * Choose a seeded shared source and return the real v2 preview the editor saw.
 */
async function chooseCblSource(
  page: Page,
  builder: ReturnType<typeof builderSection>,
  sourceName: string,
): Promise<ReplacementPreview> {
  const search = page.getByLabel('Search global CBL sources')
  // A canceled or committed review closes the picker; reopen it first.
  if (!(await search.isVisible())) {
    await builder.getByRole('button', { name: 'Replace using CBL' }).click()
  }
  await search.fill(sourceName)
  await page.getByRole('button', { name: 'Find CBLs' }).click()
  const previewResponse = page.waitForResponse(
    (response) =>
      new URL(response.url()).pathname.endsWith('/replacements:preview') &&
      response.request().method() === 'POST',
  )
  await page.getByRole('button', { name: new RegExp(sourceName) }).click()
  const response = await previewResponse
  expect(response.ok(), await response.text()).toBeTruthy()
  await expect(page.getByTestId('cbl-replace-review')).toBeVisible()
  // SAFETY: the test reads only the preview fields listed in this type.
  return (await response.json()) as ReplacementPreview
}

const isCommit = (url: string) =>
  new URL(url).pathname.endsWith('/replacements')

/**
 * Confirm the reviewed replacement, answering the intentional strict-order
 * waiting-change dialog when the server asks for it, and return the commit.
 */
async function confirmReplacement(page: Page): Promise<ReplacementCommit> {
  const commitResponse = page.waitForResponse(
    (response) => isCommit(response.url()) && response.request().method() === 'POST',
  )
  await page.getByTestId('confirm-replace').click()
  const dialog = page.getByRole('dialog', { name: 'Confirm replacement waiting changes' })
  const first = await Promise.race([
    commitResponse.then(() => 'commit' as const),
    dialog.waitFor({ state: 'visible', timeout: 5000 }).then(() => 'dialog' as const).catch(() => 'commit' as const),
  ])
  if (first === 'dialog') {
    await dialog.getByRole('button', { name: 'Confirm and replace' }).click()
  }
  const response = await commitResponse
  expect(response.ok(), await response.text()).toBeTruthy()
  // SAFETY: the test reads only the commit fields listed in this type.
  return (await response.json()) as ReplacementCommit
}

/** Undo the last replacement, answering an intentional waiting-change dialog. */
async function undoLastReplacement(page: Page, builder: ReturnType<typeof builderSection>) {
  const undoResponse = page.waitForResponse(
    (response) =>
      new URL(response.url()).pathname.endsWith('/replacements:undo') &&
      response.request().method() === 'POST',
  )
  await builder.getByRole('button', { name: 'Undo last save' }).click()
  const dialog = page.getByRole('dialog', { name: 'Confirm undo waiting changes' })
  const first = await Promise.race([
    undoResponse.then(() => 'commit' as const),
    dialog.waitFor({ state: 'visible', timeout: 5000 }).then(() => 'dialog' as const).catch(() => 'commit' as const),
  ])
  if (first === 'dialog') {
    await dialog.getByRole('button', { name: 'Confirm and restore' }).click()
  }
  const response = await undoResponse
  expect(response.ok(), await response.text()).toBeTruthy()
  // SAFETY: the test reads only the undo fields listed in this type.
  return (await response.json()) as ReplacementUndo
}

test.describe('CBL replacement review', () => {
  test('replaces one of two identically named lists through the real v2 endpoints', async ({
    authenticatedPage,
  }) => {
    const page = authenticatedPage
    const suffix = Date.now()
    const sharedName = `Same Name List ${suffix}`
    const firstTitle = `Same Name First ${suffix}`
    const secondTitle = `Same Name Second ${suffix}`
    const sourceTitle = `Same Name Replacement ${suffix}`
    const first = await createThread(page, { title: firstTitle, issues_remaining: 1, total_issues: 1 })
    const second = await createThread(page, { title: secondTitle, issues_remaining: 1, total_issues: 1 })
    const source = await createThread(page, { title: sourceTitle, issues_remaining: 1, total_issues: 1 })
    const firstIssueId = await getFirstIssueId(page, first.id)
    const secondIssueId = await getFirstIssueId(page, second.id)
    const sourceIssueId = await getFirstIssueId(page, source.id)
    const firstListId = await createReadingList(page, sharedName, [firstIssueId], 'loose')
    const secondListId = await createReadingList(page, sharedName, [secondIssueId], 'loose')
    expect(firstListId).not.toBe(secondListId)

    const seeded = seedCblSource({
      name: `Same Name Source ${suffix}`,
      entries: [
        {
          seriesName: sourceTitle,
          issueNumber: '1',
          comicvineIssueId: `same-name-cv-${suffix}`,
        },
      ],
    })
    const builder = await openBuilder(page)
    await selectReadingList(page, builder, firstListId)
    const preview = await chooseCblSource(page, builder, seeded.name)
    expect(preview.target_list_id).toBe(firstListId)
    await expect(page.getByTestId('cbl-replace-review')).toContainText(
      `Reading List #${firstListId}`,
    )
    await expect(page.getByTestId('cbl-replace-graph-impact')).toContainText('Waits-on links')
    // A saved entry the source does not contain stays checked by default.
    await expect(page.getByTestId(`toggle-${firstIssueId}`)).toBeChecked()
    await expect(page.getByTestId(`manual-${firstIssueId}`)).toBeVisible()

    const commit = await confirmReplacement(page)
    expect(commit.preserved_manual_issue_ids).toEqual([firstIssueId])
    expect(commit.replayed).toBe(false)
    await expect(builder.getByRole('status')).toContainText('Replaced this Reading List')
    await expect(page.getByLabel('Custom CBL', { exact: true })).toHaveValue(String(firstListId))

    expect((await getReadingList(page, firstListId)).entries.map((entry) => entry.issue_id))
      .toEqual([sourceIssueId, firstIssueId])
    expect((await getReadingList(page, secondListId)).entries.map((entry) => entry.issue_id))
      .toEqual([secondIssueId])

    // Reopening targets the same owned list; canceling must not write again.
    await chooseCblSource(page, builder, seeded.name)
    await page.getByTestId('cancel-replace').click()
    await expect(page.getByTestId('cbl-replace-review')).not.toBeVisible()
    expect((await getReadingList(page, firstListId)).entries.map((entry) => entry.issue_id))
      .toEqual([sourceIssueId, firstIssueId])
    expect(replacementSnapshotCount(firstListId)).toBe(1)

    // Undo restores only the targeted list and keeps the same editor selected.
    await undoLastReplacement(page, builder)
    expect((await getReadingList(page, firstListId)).entries.map((entry) => entry.issue_id))
      .toEqual([firstIssueId])
    expect((await getReadingList(page, secondListId)).entries.map((entry) => entry.issue_id))
      .toEqual([secondIssueId])
    await expect(page.getByLabel('Custom CBL', { exact: true })).toHaveValue(String(firstListId))
  })

  test('requires explicit opt-out before dropping saved manual extras and keeps history on Undo', async ({
    authenticatedPage,
  }) => {
    const page = authenticatedPage
    const suffix = Date.now()
    const manualTitle = `Opt Out Manual ${suffix}`
    const sourceTitle = `Opt Out Source ${suffix}`
    const manual = await createThread(page, { title: manualTitle, issues_remaining: 1, total_issues: 1 })
    const source = await createThread(page, { title: sourceTitle, issues_remaining: 1, total_issues: 1 })
    const manualIssueId = await getFirstIssueId(page, manual.id)
    const sourceIssueId = await getFirstIssueId(page, source.id)
    const listId = await createReadingList(page, `Opt Out List ${suffix}`, [manualIssueId], 'loose')
    const seeded = seedCblSource({
      name: `Opt Out Source List ${suffix}`,
      entries: [
        {
          seriesName: sourceTitle,
          issueNumber: '1',
          comicvineIssueId: `opt-out-cv-${suffix}`,
        },
      ],
    })

    const builder = await openBuilder(page)
    await selectReadingList(page, builder, listId)
    await chooseCblSource(page, builder, seeded.name)
    await page.getByTestId(`toggle-${manualIssueId}`).uncheck()
    await expect(page.getByTestId('confirm-manual-removal')).toBeVisible()
    await expect(page.getByTestId('confirm-replace')).toBeDisabled()
    await page.getByTestId('confirm-manual-removal').check()
    await expect(page.getByTestId('confirm-replace')).toBeEnabled()
    await confirmReplacement(page)
    expect((await getReadingList(page, listId)).entries.map((entry) => entry.issue_id))
      .toEqual([sourceIssueId])

    // A rating made after the replacement is durable history, not list state.
    const headers = await authHeaders(page)
    await offerThreadAsPending(page, manual.id)
    const rating = await page.request.patch(`/api/v2/issues/${manualIssueId}`, {
      headers,
      data: {
        status: 'read',
        rating: 4.5,
        idempotency_key: `test-cbl-undo-${manualIssueId}-${Date.now()}`,
        source: 'direct',
      },
    })
    expect(rating.ok(), await rating.text()).toBeTruthy()
    const sessionsBefore = await page.request.get('/api/v2/readingSessions', { headers })
    expect(sessionsBefore.ok(), await sessionsBefore.text()).toBeTruthy()
    // SAFETY: the test reads only the session collection from the list response.
    const sessionsBeforeBody = (await sessionsBefore.json()) as { reading_sessions: unknown[] }

    await undoLastReplacement(page, builder)
    await expect(builder.getByRole('status')).toContainText(
      'Read history and ratings were not changed',
    )
    expect((await getReadingList(page, listId)).entries.map((entry) => entry.issue_id))
      .toEqual([manualIssueId])
    await expect(page.getByLabel('Custom CBL', { exact: true })).toHaveValue(String(listId))
    const thread = await page.request.get(`/api/v1/threads/${manual.id}`, { headers })
    // SAFETY: the test reads only last_rating from the thread detail.
    expect(((await thread.json()) as { last_rating: number | null }).last_rating).toBe(4.5)
    const sessionsAfter = await page.request.get('/api/v2/readingSessions', { headers })
    // SAFETY: the test reads only the session collection from the list response.
    const sessionsAfterBody = (await sessionsAfter.json()) as { reading_sessions: unknown[] }
    expect(sessionsAfterBody.reading_sessions).toEqual(sessionsBeforeBody.reading_sessions)
  })

  test('cancel, stale list and stale source leave the owned list untouched', async ({
    authenticatedPage, allowExpectedBrowserFailures,
  }) => {
    const page = authenticatedPage
    const suffix = Date.now()
    const firstTitle = `Stale First ${suffix}`
    const secondTitle = `Stale Second ${suffix}`
    const first = await createThread(page, { title: firstTitle, issues_remaining: 1, total_issues: 1 })
    const second = await createThread(page, { title: secondTitle, issues_remaining: 1, total_issues: 1 })
    const firstIssueId = await getFirstIssueId(page, first.id)
    const secondIssueId = await getFirstIssueId(page, second.id)
    const listId = await createReadingList(
      page, `Stale List ${suffix}`, [firstIssueId, secondIssueId], 'loose',
    )
    const seeded = seedCblSource({
      name: `Stale Source List ${suffix}`,
      entries: [
        {
          seriesName: firstTitle,
          issueNumber: '1',
          comicvineIssueId: `stale-cv-${suffix}`,
        },
      ],
    })
    allowExpectedBrowserFailures.allow(
      { category: 'console', message: 'status of 409 (Conflict)' },
      { category: 'console', message: 'AxiosError: Request failed with status code 409' },
    )

    const builder = await openBuilder(page)
    await selectReadingList(page, builder, listId)
    await chooseCblSource(page, builder, seeded.name)
    await page.getByTestId('cancel-replace').click()
    expect((await getReadingList(page, listId)).entries.map((entry) => entry.issue_id))
      .toEqual([firstIssueId, secondIssueId])

    // Another save changes the list version while the review is open.
    await chooseCblSource(page, builder, seeded.name)
    const current = await getReadingList(page, listId)
    const headers = await authHeaders(page)
    const changed = await page.request.put(`/api/v2/reading-lists/${listId}`, {
      headers,
      data: {
        name: current.name,
        description: `${current.description} changed`,
        mode: current.mode,
        issue_ids: current.entries.map((entry) => entry.issue_id),
        entry_intents: Object.fromEntries(
          current.entries.map((entry) => [entry.issue_id, { gate: 'none', skipped: false }]),
        ),
        checkpoint_issue_ids: [],
        expected_updated_at: current.updated_at,
      },
    })
    expect(changed.ok(), await changed.text()).toBeTruthy()
    const staleListRejection = page.waitForResponse(
      (response) => isCommit(response.url()) && response.status() === 409,
    )
    await page.getByTestId('confirm-replace').click()
    await staleListRejection
    await expect(builder.getByRole('alert')).toContainText(
      'This Reading List changed after you reviewed it. Nothing was changed.',
    )
    expect((await getReadingList(page, listId)).entries.map((entry) => entry.issue_id))
      .toEqual([firstIssueId, secondIssueId])

    // Re-choosing the same source refreshes the list version, then the shared
    // source revision advances underneath the open review.
    await chooseCblSource(page, builder, seeded.name)
    advanceCblSourceRevision(seeded)
    const staleSourceRejection = page.waitForResponse(
      (response) => isCommit(response.url()) && response.status() === 409,
    )
    await page.getByTestId('confirm-replace').click()
    await staleSourceRejection
    await expect(builder.getByRole('alert')).toContainText(
      'The CBL source changed after you reviewed it. Nothing was changed.',
    )
    expect((await getReadingList(page, listId)).entries.map((entry) => entry.issue_id))
      .toEqual([firstIssueId, secondIssueId])
    expect(replacementSnapshotCount(listId)).toBe(0)
  })

  test('concurrent and retried commits replay one snapshot', async ({
    authenticatedPage,
  }) => {
    const page = authenticatedPage
    const suffix = Date.now()
    const firstTitle = `Retry First ${suffix}`
    const manualTitle = `Retry Manual ${suffix}`
    const sourceTitle = `Retry Source ${suffix}`
    const first = await createThread(page, { title: firstTitle, issues_remaining: 1, total_issues: 1 })
    const manual = await createThread(page, { title: manualTitle, issues_remaining: 1, total_issues: 1 })
    const source = await createThread(page, { title: sourceTitle, issues_remaining: 1, total_issues: 1 })
    const firstIssueId = await getFirstIssueId(page, first.id)
    const manualIssueId = await getFirstIssueId(page, manual.id)
    await getFirstIssueId(page, source.id)
    const listId = await createReadingList(
      page, `Retry List ${suffix}`, [firstIssueId, manualIssueId], 'loose',
    )
    const seeded = seedCblSource({
      name: `Retry Source List ${suffix}`,
      entries: [
        {
          seriesName: sourceTitle,
          issueNumber: '1',
          comicvineIssueId: `retry-cv-${suffix}`,
        },
      ],
    })
    const headers = await authHeaders(page)
    const previewResponse = await page.request.post(
      `/api/v2/reading-lists/${listId}/replacements:preview`,
      { headers, data: { source_list_id: seeded.id, series_decisions: {}, entry_decisions: {} } },
    )
    expect(previewResponse.ok(), await previewResponse.text()).toBeTruthy()
    // SAFETY: the test reads only the preview fields listed in this type.
    const preview = (await previewResponse.json()) as ReplacementPreview
    const commitBody = {
      source_list_id: seeded.id,
      content_hash: preview.content_hash,
      revision_sha: preview.revision_sha,
      expected_updated_at: preview.expected_updated_at,
      issue_ids: preview.after.map((entry) => entry.issue_id),
      entry_intents: {},
      confirm_manual_removals: false,
      idempotency_key: `retry-commit-${listId}-${suffix}`,
      series_decisions: {},
      entry_decisions: {},
    }
    const post = () =>
      page.request.post(`/api/v2/reading-lists/${listId}/replacements`, {
        headers,
        data: commitBody,
      })
    const [left, right] = await Promise.all([post(), post()])
    expect(left.ok(), await left.text()).toBeTruthy()
    expect(right.ok(), await right.text()).toBeTruthy()
    // SAFETY: the test reads only the commit fields listed in this type.
    const commits = [await left.json(), await right.json()] as ReplacementCommit[]
    expect(new Set(commits.map((commit) => commit.snapshot_id)).size).toBe(1)
    expect(commits.map((commit) => commit.replayed).sort()).toEqual([false, true])
    const retried = await post()
    expect(retried.ok(), await retried.text()).toBeTruthy()
    // SAFETY: the test reads only the commit fields listed in this type.
    const replay = (await retried.json()) as ReplacementCommit
    expect(replay.replayed).toBe(true)
    expect(replay.snapshot_id).toBe(commits[0].snapshot_id)
    expect(replacementSnapshotCount(listId)).toBe(1)
    expect((await getReadingList(page, listId)).entries.map((entry) => entry.issue_id))
      .toEqual(preview.after.map((entry) => entry.issue_id))

    const undoResponse = await page.request.post(
      `/api/v2/reading-lists/${listId}/replacements:undo`,
      {
        headers,
        data: {
          snapshot_id: replay.snapshot_id,
          expected_updated_at: replay.updated_at,
          idempotency_key: `retry-undo-${listId}-${suffix}`,
        },
      },
    )
    expect(undoResponse.ok(), await undoResponse.text()).toBeTruthy()
    // SAFETY: the test reads only the undo fields listed in this type.
    const undo = (await undoResponse.json()) as ReplacementUndo
    expect(undo.restored_issue_ids).toEqual([firstIssueId, manualIssueId])
    expect((await getReadingList(page, listId)).entries.map((entry) => entry.issue_id))
      .toEqual([firstIssueId, manualIssueId])
  })

  test('a saved overlap choice survives replacement and agrees with Roll', async ({
    authenticatedPage,
  }) => {
    const page = authenticatedPage
    const suffix = Date.now()
    const firstTitle = `Overlap First ${suffix}`
    const secondTitle = `Overlap Second ${suffix}`
    const first = await createThread(page, { title: firstTitle, issues_remaining: 1, total_issues: 1 })
    const second = await createThread(page, { title: secondTitle, issues_remaining: 1, total_issues: 1 })
    const firstIssueId = await getFirstIssueId(page, first.id)
    const secondIssueId = await getFirstIssueId(page, second.id)
    const firstVolume = `88${suffix}`.slice(0, 10)
    const secondVolume = `99${suffix}`.slice(0, 10)
    mapThreadToComicvineVolume(first.id, firstVolume)
    mapThreadToComicvineVolume(second.id, secondVolume)

    const planId = await createReadingPlan(page, `Overlap Plan ${suffix}`)
    const listId = await createReadingList(page, `Overlap List ${suffix}`, [secondIssueId, firstIssueId])
    await applyReadingList(page, listId, planId)
    const saved = await saveOverlapChoice(page, listId, `comicvine:${firstVolume}`, `comicvine:${secondVolume}`)
    expect(saved.decisions).toHaveLength(1)
    const blockedBefore = {
      first: await isThreadBlocked(page, first.id),
      second: await isThreadBlocked(page, second.id),
    }

    const seeded = seedCblSource({
      name: `Overlap Source List ${suffix}`,
      entries: [
        {
          seriesName: secondTitle,
          issueNumber: '1',
          comicvineIssueId: `overlap-second-${suffix}`,
          comicvineVolumeId: secondVolume,
        },
        {
          seriesName: firstTitle,
          issueNumber: '1',
          comicvineIssueId: `overlap-first-${suffix}`,
          comicvineVolumeId: firstVolume,
        },
      ],
    })
    const builder = await openBuilder(page)
    await page.getByLabel('Custom CBL', { exact: true }).selectOption(String(listId))
    const preview = await chooseCblSource(page, builder, seeded.name)
    const savedPair = overlapDecisionIdentityPair(listId)
    expect(savedPair).not.toBeNull()
    expect(preview.overlap_decisions).toHaveLength(1)
    expect(preview.overlap_decisions[0]).toMatchObject({
      continuing_external_identity_id: savedPair?.continuing,
      waiting_external_identity_id: savedPair?.waiting,
    })
    await confirmReplacement(page)
    const afterSave = await getOverlapDecisions(page, listId)
    expect(afterSave.decisions.map((decision) => [
      decision.continuing_volume_id, decision.waiting_volume_id,
    ])).toEqual([[`comicvine:${firstVolume}`, `comicvine:${secondVolume}`]])
    expect({
      first: await isThreadBlocked(page, first.id),
      second: await isThreadBlocked(page, second.id),
    }).toEqual(blockedBefore)

    await undoLastReplacement(page, builder)
    const afterUndo = await getOverlapDecisions(page, listId)
    expect(afterUndo.decisions.map((decision) => [
      decision.continuing_volume_id, decision.waiting_volume_id,
    ])).toEqual([[`comicvine:${firstVolume}`, `comicvine:${secondVolume}`]])
    expect({
      first: await isThreadBlocked(page, first.id),
      second: await isThreadBlocked(page, second.id),
    }).toEqual(blockedBefore)
  })
})
