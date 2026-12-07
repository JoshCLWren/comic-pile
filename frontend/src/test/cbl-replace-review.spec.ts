/**
 * #6093 browser acceptance for transactional CBL replacement.
 *
 * Every scenario runs against the real native v2 API and one disposable
 * PostgreSQL database: shared CBL sources are seeded as rows, then the reader
 * drives the actual preview, commit and Undo endpoints through the canonical
 * owned Reading List editor. No replacement response is mocked, and the old
 * generic list-update path is never used as a substitute for the replacement
 * endpoints.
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

/** The owned Reading List rows the v2 API returns for one exact list. */
interface ReadingListResponse {
  id: number
  name: string
  description: string | null
  mode: string
  updated_at: string
  entries: Array<{ issue_id: number; position: number }>
}

/** One projected entry of the real v2 replacement preview. */
interface ReplacementEntryView {
  issue_id: number
  position: number
  saved: boolean
  manual: boolean
}

/** The read-only preview the real v2 endpoint returned for one review. */
interface ReplacementPreview {
  target_list_id: number
  target_list_name: string
  content_hash: string
  revision_sha: string
  expected_updated_at: string
  before: ReplacementEntryView[]
  after: ReplacementEntryView[]
  omitted_manual_issue_ids: number[]
  overlap_decisions: Array<{
    continuing_external_identity_id: number
    waiting_external_identity_id: number
  }>
}

/** The snapshot-bearing result of the real v2 replacement commit. */
interface ReplacementCommit {
  target_list_id: number
  snapshot_id: number
  updated_at: string
  applied_issue_ids: number[]
  preserved_manual_issue_ids: number[]
  replayed: boolean
}

/** The list-only result of the real v2 replacement Undo. */
interface ReplacementUndo {
  target_list_id: number
  snapshot_id: number
  restored_issue_ids: number[]
  replayed: boolean
}

/** Roll's own eligibility verdict for one owned thread. */
interface ThreadEligibility {
  is_blocked: boolean
}

const builderSection = (page: Page) =>
  page.locator('section[aria-labelledby="custom-cbl-heading"]')

const isPreview = (url: string) =>
  new URL(url).pathname.endsWith('/replacements:preview')

const isCommit = (url: string) => new URL(url).pathname.endsWith('/replacements')

const isUndo = (url: string) => new URL(url).pathname.endsWith('/replacements:undo')

/** Ordered issue IDs of one owned Reading List, read through the real v2 API. */
async function listIssueIds(page: Page, listId: number): Promise<number[]> {
  const headers = await authHeaders(page)
  const response = await page.request.get(`/api/v2/reading-lists/${listId}`, { headers })
  expect(response.ok(), await response.text()).toBeTruthy()
  // SAFETY: the test reads only the list fields listed in this type.
  const list = (await response.json()) as ReadingListResponse
  return [...list.entries]
    .sort((left, right) => left.position - right.position)
    .map((entry) => entry.issue_id)
}

/** Create one owned Reading List through the real v2 API. */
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
  // SAFETY: the test reads only the created list id.
  return ((await response.json()) as { id: number }).id
}

/** Change one owned list's version without touching its membership. */
async function touchReadingList(page: Page, listId: number): Promise<void> {
  const headers = await authHeaders(page)
  const current = await page.request.get(`/api/v2/reading-lists/${listId}`, { headers })
  expect(current.ok(), await current.text()).toBeTruthy()
  // SAFETY: the test reads only the list fields listed in this type.
  const list = (await current.json()) as ReadingListResponse
  const response = await page.request.put(`/api/v2/reading-lists/${listId}`, {
    headers,
    data: {
      name: list.name,
      description: `${list.description ?? ''} re-saved`,
      mode: list.mode,
      issue_ids: list.entries.map((entry) => entry.issue_id),
      entry_intents: Object.fromEntries(
        list.entries.map((entry) => [entry.issue_id, { gate: 'none', skipped: false }]),
      ),
      checkpoint_issue_ids: [],
      expected_updated_at: list.updated_at,
    },
  })
  expect(response.ok(), await response.text()).toBeTruthy()
}

/** Roll's blocking verdict for one owned thread, read through the real v2 API. */
async function isThreadBlocked(page: Page, threadId: number): Promise<boolean> {
  const headers = await authHeaders(page)
  const response = await page.request.get(`/api/v2/threads/${threadId}/eligibility`, {
    headers,
  })
  expect(response.ok(), await response.text()).toBeTruthy()
  // SAFETY: the test reads only is_blocked from the eligibility response.
  return ((await response.json()) as ThreadEligibility).is_blocked
}

/**
 * Open the canonical editor for one exact owned Reading List.
 *
 * The route binds the builder to that exact list ID, so a same-named sibling can
 * never become the edit target.
 */
async function openOwnedListEditor(page: Page, listId: number, listName: string): Promise<void> {
  await page.goto(`/reading-lists/${listId}`, { waitUntil: 'domcontentloaded' })
  const builder = builderSection(page)
  await expect(builder).toBeVisible()
  // Scoped to the exact "Name" field: the create form also has a name input.
  await expect(builder.getByRole('textbox', { name: 'Name', exact: true }))
    .toHaveValue(listName)
  await expect(page.getByLabel('Custom CBL', { exact: true })).toHaveValue(String(listId))
}

/**
 * Choose one seeded shared source inside the open review and return the real
 * v2 preview the editor received.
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
    (response) => isPreview(response.url()) && response.request().method() === 'POST',
  )
  const escaped = sourceName.replace(/[.*+?^${}()|[\]\\]/g, '\\$&')
  await page.getByRole('button', { name: new RegExp(escaped) }).click()
  const response = await previewResponse
  expect(response.ok(), await response.text()).toBeTruthy()
  await expect(page.getByTestId('cbl-replace-review')).toBeVisible()
  // SAFETY: the test reads only the preview fields listed in this type.
  return (await response.json()) as ReplacementPreview
}

/** Confirm the reviewed replacement and return the real v2 commit result. */
async function confirmReplacement(page: Page): Promise<ReplacementCommit> {
  const commitResponse = page.waitForResponse(
    (response) => isCommit(response.url()) && response.request().method() === 'POST',
  )
  await page.getByTestId('confirm-replace').click()
  const response = await commitResponse
  expect(response.ok(), await response.text()).toBeTruthy()
  // SAFETY: the test reads only the commit fields listed in this type.
  return (await response.json()) as ReplacementCommit
}

/** Undo the last replacement through the real v2 endpoint. */
async function undoLastReplacement(
  page: Page,
  builder: ReturnType<typeof builderSection>,
): Promise<ReplacementUndo> {
  const undoResponse = page.waitForResponse(
    (response) => isUndo(response.url()) && response.request().method() === 'POST',
  )
  await builder.getByRole('button', { name: 'Undo last save' }).click()
  const response = await undoResponse
  expect(response.ok(), await response.text()).toBeTruthy()
  // SAFETY: the test reads only the undo fields listed in this type.
  return (await response.json()) as ReplacementUndo
}

/** One owned thread plus its single issue, created through the real v2 API. */
async function createThreadWithIssue(
  page: Page,
  title: string,
): Promise<{ threadId: number; issueId: number }> {
  const thread = await createThread(page, {
    title,
    issues_remaining: 1,
    total_issues: 1,
  })
  const issueId = await getFirstIssueId(page, thread.id)
  return { threadId: thread.id, issueId }
}

test.describe('CBL replacement review', () => {
  test('replaces one of two identically named Reading Lists through the real v2 endpoints', async ({
    authenticatedPage,
  }) => {
    const page = authenticatedPage
    const suffix = Date.now()
    const sharedName = `Same Name List ${suffix}`
    const firstTitle = `Same Name First ${suffix}`
    const secondTitle = `Same Name Second ${suffix}`
    const sourceTitle = `Same Name Replacement ${suffix}`
    const first = await createThreadWithIssue(page, firstTitle)
    const second = await createThreadWithIssue(page, secondTitle)
    const source = await createThreadWithIssue(page, sourceTitle)
    const firstListId = await createReadingList(
      page, sharedName, 'first owned list', [first.issueId], 'loose',
    )
    const secondListId = await createReadingList(
      page, sharedName, 'second owned list', [second.issueId], 'loose',
    )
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
    const builder = builderSection(page)
    await openOwnedListEditor(page, firstListId, sharedName)
    const preview = await chooseCblSource(page, builder, seeded.name)

    // The preview targets the exact owned list the URL addressed, never a
    // same-named sibling, and its version token guards the later commit.
    expect(preview.target_list_id).toBe(firstListId)
    expect(preview.target_list_name).toBe(sharedName)
    expect(preview.expected_updated_at).toBeTruthy()
    expect(preview.after.map((entry) => entry.issue_id))
      .toEqual([source.issueId, first.issueId])
    expect(preview.before.filter((entry) => entry.saved).map((entry) => entry.issue_id))
      .toEqual([first.issueId])
    await expect(page.getByTestId('cbl-replace-review')).toContainText(
      `Reading List #${firstListId}`,
    )
    await expect(page.getByTestId('cbl-replace-graph-impact')).toContainText('Waits-on links')
    // The saved entry the source does not contain stays checked by default.
    await expect(page.getByTestId(`toggle-${first.issueId}`)).toBeChecked()
    await expect(page.getByTestId(`manual-${first.issueId}`)).toBeVisible()

    const commit = await confirmReplacement(page)
    expect(commit.target_list_id).toBe(firstListId)
    expect(commit.preserved_manual_issue_ids).toEqual([first.issueId])
    expect(commit.replayed).toBe(false)
    await expect(builder.getByRole('status')).toContainText('Replaced this Reading List')
    await expect(page.getByLabel('Custom CBL', { exact: true })).toHaveValue(String(firstListId))

    expect(await listIssueIds(page, firstListId))
      .toEqual([source.issueId, first.issueId])
    expect(await listIssueIds(page, secondListId)).toEqual([second.issueId])
    expect(replacementSnapshotCount(firstListId)).toBe(1)

    // Reopening the review still targets the same owned list; canceling writes
    // nothing, so the list keeps exactly the committed membership.
    await chooseCblSource(page, builder, seeded.name)
    await expect(page.getByTestId('cbl-replace-review')).toContainText(
      `Reading List #${firstListId}`,
    )
    await page.getByTestId('cancel-replace').click()
    await expect(page.getByTestId('cbl-replace-review')).not.toBeVisible()
    expect(await listIssueIds(page, firstListId))
      .toEqual([source.issueId, first.issueId])
    expect(replacementSnapshotCount(firstListId)).toBe(1)

    // Undo restores only the targeted list and never the same-named sibling.
    const undo = await undoLastReplacement(page, builder)
    expect(undo.target_list_id).toBe(firstListId)
    expect(undo.restored_issue_ids).toEqual([first.issueId])
    expect(await listIssueIds(page, firstListId)).toEqual([first.issueId])
    expect(await listIssueIds(page, secondListId)).toEqual([second.issueId])
    await expect(builder.getByRole('status')).toContainText('Read history and ratings were not changed')
    await expect(page.getByLabel('Custom CBL', { exact: true })).toHaveValue(String(firstListId))
    await expect(builder.getByRole('button', { name: 'Undo last save' })).toHaveCount(0)

    // A fresh mount of the editor still returns to the exact owned list.
    await openOwnedListEditor(page, firstListId, sharedName)
    expect(await listIssueIds(page, firstListId)).toEqual([first.issueId])
  })

  test('requires explicit opt-out before dropping saved manual extras and keeps history on Undo', async ({
    authenticatedPage,
  }) => {
    const page = authenticatedPage
    const suffix = Date.now()
    const manualTitle = `Opt Out Manual ${suffix}`
    const sourceTitle = `Opt Out Source ${suffix}`
    const manual = await createThreadWithIssue(page, manualTitle)
    const source = await createThreadWithIssue(page, sourceTitle)
    const listId = await createReadingList(
      page, `Opt Out List ${suffix}`, 'opt-out target', [manual.issueId], 'loose',
    )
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

    const builder = builderSection(page)
    await openOwnedListEditor(page, listId, `Opt Out List ${suffix}`)
    const preview = await chooseCblSource(page, builder, seeded.name)
    expect(preview.omitted_manual_issue_ids).toEqual([manual.issueId])
    // The saved manual entry is kept checked by default.
    await expect(page.getByTestId(`toggle-${manual.issueId}`)).toBeChecked()

    // Dropping it needs the explicit opt-out before any commit is allowed.
    await page.getByTestId(`toggle-${manual.issueId}`).uncheck()
    await expect(page.getByTestId('cbl-replace-manual-removal')).toBeVisible()
    await expect(page.getByTestId('confirm-replace')).toBeDisabled()
    await page.getByTestId('confirm-manual-removal').check()
    await expect(page.getByTestId('confirm-replace')).toBeEnabled()

    const commit = await confirmReplacement(page)
    expect(commit.target_list_id).toBe(listId)
    expect(commit.applied_issue_ids).toEqual([source.issueId])
    expect(commit.preserved_manual_issue_ids).toEqual([])
    expect(await listIssueIds(page, listId)).toEqual([source.issueId])

    // A rating made after the replacement is durable history, not list state.
    const headers = await authHeaders(page)
    await offerThreadAsPending(page, manual.threadId)
    const rating = await page.request.patch(`/api/v2/issues/${manual.issueId}`, {
      headers,
      data: {
        status: 'read',
        rating: 4.5,
        idempotency_key: `cbl-undo-rating-${manual.issueId}-${suffix}`,
        source: 'direct',
      },
    })
    expect(rating.ok(), await rating.text()).toBeTruthy()
    const sessionsBefore = await page.request.get('/api/v2/readingSessions', { headers })
    expect(sessionsBefore.ok(), await sessionsBefore.text()).toBeTruthy()
    // SAFETY: the test reads only the session collection from the list response.
    const sessionsBeforeBody = (await sessionsBefore.json()) as { reading_sessions: unknown[] }

    const undo = await undoLastReplacement(page, builder)
    expect(undo.target_list_id).toBe(listId)
    expect(undo.restored_issue_ids).toEqual([manual.issueId])
    await expect(builder.getByRole('status')).toContainText(
      'Read history and ratings were not changed',
    )
    expect(await listIssueIds(page, listId)).toEqual([manual.issueId])
    await expect(page.getByLabel('Custom CBL', { exact: true })).toHaveValue(String(listId))

    // Read history and the rating survive the Undo untouched.
    const thread = await page.request.get(`/api/v2/threads/${manual.threadId}`, { headers })
    expect(thread.ok(), await thread.text()).toBeTruthy()
    // SAFETY: the test reads only last_rating from the thread detail.
    expect(((await thread.json()) as { last_rating: number | null }).last_rating).toBe(4.5)
    const sessionsAfter = await page.request.get('/api/v2/readingSessions', { headers })
    // SAFETY: the test reads only the session collection from the list response.
    const sessionsAfterBody = (await sessionsAfter.json()) as { reading_sessions: unknown[] }
    expect(sessionsAfterBody.reading_sessions).toEqual(sessionsBeforeBody.reading_sessions)
  })

  test('cancel, stale list version and stale source leave the owned list untouched', async ({
    authenticatedPage, allowExpectedBrowserFailures,
  }) => {
    const page = authenticatedPage
    const suffix = Date.now()
    const firstTitle = `Stale First ${suffix}`
    const secondTitle = `Stale Second ${suffix}`
    const first = await createThreadWithIssue(page, firstTitle)
    const second = await createThreadWithIssue(page, secondTitle)
    const listId = await createReadingList(
      page, `Stale List ${suffix}`, 'stale target', [first.issueId, second.issueId], 'loose',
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
    // The server's 409 rejections are intentional: the browser client logs the
    // failed response, and the owned list must stay exactly as it was.
    allowExpectedBrowserFailures.allow(
      { category: 'console', message: 'status of 409 (Conflict)' },
      { category: 'console', message: 'AxiosError: Request failed with status code 409' },
    )

    const builder = builderSection(page)
    await openOwnedListEditor(page, listId, `Stale List ${suffix}`)
    await chooseCblSource(page, builder, seeded.name)
    await page.getByTestId('cancel-replace').click()
    expect(await listIssueIds(page, listId)).toEqual([first.issueId, second.issueId])

    // Another save moves the list version while this review stays open.
    await chooseCblSource(page, builder, seeded.name)
    await touchReadingList(page, listId)
    const staleListRejection = page.waitForResponse(
      (response) => isCommit(response.url()) && response.status() === 409,
    )
    await page.getByTestId('confirm-replace').click()
    await staleListRejection
    await expect(builder.getByRole('alert')).toContainText(
      'This Reading List changed after you reviewed it. Nothing was changed.',
    )
    expect(await listIssueIds(page, listId)).toEqual([first.issueId, second.issueId])
    expect(replacementSnapshotCount(listId)).toBe(0)

    // Re-choosing refreshes the list version, then the shared source revision
    // advances underneath the still-open review.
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
    expect(await listIssueIds(page, listId)).toEqual([first.issueId, second.issueId])
    expect(replacementSnapshotCount(listId)).toBe(0)
  })

  test('concurrent and retried commits replay one snapshot', async ({ authenticatedPage }) => {
    const page = authenticatedPage
    const suffix = Date.now()
    const firstTitle = `Retry First ${suffix}`
    const manualTitle = `Retry Manual ${suffix}`
    const sourceTitle = `Retry Source ${suffix}`
    const first = await createThreadWithIssue(page, firstTitle)
    const manual = await createThreadWithIssue(page, manualTitle)
    const source = await createThreadWithIssue(page, sourceTitle)
    const listId = await createReadingList(
      page, `Retry List ${suffix}`, 'concurrent target',
      [first.issueId, manual.issueId], 'loose',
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

    // Two concurrent writers race for the same replacement: one writes, the
    // other replays the first result instead of writing a second list.
    const [left, right] = await Promise.all([post(), post()])
    expect(left.ok(), await left.text()).toBeTruthy()
    expect(right.ok(), await right.text()).toBeTruthy()
    // SAFETY: the test reads only the commit fields listed in this type.
    const commits = [await left.json(), await right.json()] as ReplacementCommit[]
    expect(new Set(commits.map((commit) => commit.snapshot_id)).size).toBe(1)
    expect(commits.map((commit) => commit.replayed).sort()).toEqual([false, true])
    expect(replacementSnapshotCount(listId)).toBe(1)

    // An exact retry replays the same snapshot rather than applying twice.
    const retried = await post()
    expect(retried.ok(), await retried.text()).toBeTruthy()
    // SAFETY: the test reads only the commit fields listed in this type.
    const replay = (await retried.json()) as ReplacementCommit
    expect(replay.replayed).toBe(true)
    expect(replay.snapshot_id).toBe(commits[0].snapshot_id)
    expect(await listIssueIds(page, listId))
      .toEqual(preview.after.map((entry) => entry.issue_id))

    // Undo restores exactly the pre-replacement membership.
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
    expect(undo.restored_issue_ids).toEqual([first.issueId, manual.issueId])
    expect(await listIssueIds(page, listId)).toEqual([first.issueId, manual.issueId])
  })

  test('a saved overlap choice survives replacement and agrees with Roll', async ({
    authenticatedPage,
  }) => {
    const page = authenticatedPage
    const suffix = Date.now()
    const firstTitle = `Overlap First ${suffix}`
    const secondTitle = `Overlap Second ${suffix}`
    const first = await createThreadWithIssue(page, firstTitle)
    const second = await createThreadWithIssue(page, secondTitle)
    const firstVolume = `88${suffix}`
    const secondVolume = `99${suffix}`
    mapThreadToComicvineVolume(first.threadId, firstVolume)
    mapThreadToComicvineVolume(second.threadId, secondVolume)

    const listName = `Overlap List ${suffix}`
    const listId = await createReadingList(
      page, listName, 'overlap target', [second.issueId, first.issueId], 'strict',
    )
    const saved = await saveOverlapChoice(
      page, listId, `comicvine:${firstVolume}`, `comicvine:${secondVolume}`,
    )
    expect(saved.decisions).toHaveLength(1)
    const savedPair = overlapDecisionIdentityPair(listId)
    expect(savedPair).not.toBeNull()
    // The saved choice is what Roll sees: the continuing series is never made
    // to wait on the earlier, waiting series.
    const blockedBefore = {
      first: await isThreadBlocked(page, first.threadId),
      second: await isThreadBlocked(page, second.threadId),
    }
    expect(blockedBefore).toEqual({ first: false, second: false })

    const seeded = seedCblSource({
      name: `Overlap Source List ${suffix}`,
      entries: [
        {
          seriesName: firstTitle,
          issueNumber: '1',
          comicvineIssueId: `overlap-first-${suffix}`,
          comicvineVolumeId: firstVolume,
        },
        {
          seriesName: secondTitle,
          issueNumber: '1',
          comicvineIssueId: `overlap-second-${suffix}`,
          comicvineVolumeId: secondVolume,
        },
      ],
    })
    const builder = builderSection(page)
    await openOwnedListEditor(page, listId, listName)
    const preview = await chooseCblSource(page, builder, seeded.name)

    // The review projects the reader's saved choice, not a fresh guess.
    expect(preview.overlap_decisions).toEqual([
      {
        continuing_external_identity_id: savedPair?.continuing,
        waiting_external_identity_id: savedPair?.waiting,
      },
    ])
    await confirmReplacement(page)
    expect(await listIssueIds(page, listId)).toEqual([first.issueId, second.issueId])

    const afterSave = await getOverlapDecisions(page, listId)
    expect(afterSave.decisions.map((decision) => [
      decision.continuing_volume_id, decision.waiting_volume_id,
    ])).toEqual([[`comicvine:${firstVolume}`, `comicvine:${secondVolume}`]])
    expect({
      first: await isThreadBlocked(page, first.threadId),
      second: await isThreadBlocked(page, second.threadId),
    }).toEqual({ first: false, second: true })

    // Undoing restores the pre-replacement membership and the same stored
    // choice, so Roll agrees with the reader's saved decision again.
    await undoLastReplacement(page, builder)
    expect(await listIssueIds(page, listId)).toEqual([second.issueId, first.issueId])
    const afterUndo = await getOverlapDecisions(page, listId)
    expect(afterUndo.decisions.map((decision) => [
      decision.continuing_volume_id, decision.waiting_volume_id,
    ])).toEqual([[`comicvine:${firstVolume}`, `comicvine:${secondVolume}`]])
    expect({
      first: await isThreadBlocked(page, first.threadId),
      second: await isThreadBlocked(page, second.threadId),
    }).toEqual(blockedBefore)
  })
})