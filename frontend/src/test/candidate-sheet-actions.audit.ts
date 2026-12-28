import type { Page } from '@playwright/test'
import { expect, test } from './fixtures'
import { openRollPage } from './rollStageFixtures'
import { openRollCandidates } from './rollCandidates'

function viewportFor(projectName: string) {
  return projectName.includes('phone')
    ? { width: 390, height: 700 }
    : { width: 1440, height: 900 }
}

function stageCards(issueIds: number[]) {
  return {
    items: issueIds.map((issueId) => ({
      issue_id: issueId,
      thread_id: issueId / 10,
      thread_title: `Stage Comic ${issueId / 10}`,
      issue_number: '1',
      status: 'unread',
      mapping_state: 'unmapped',
      has_confirmed_identity: false,
      cover_image_url: null,
    })),
  }
}

async function openStageCandidate(page: Page, projectName: string) {
  await openRollPage(page, viewportFor(projectName))
  await openRollCandidates(page)
  await page
    .getByTestId('roll-candidates-dialog')
    .getByRole('button', { name: /^Die face 1:/ })
    .click()
  const sheet = page.getByTestId('roll-candidate-actions-modal')
  await expect(sheet).toBeVisible()
  return sheet
}

async function installDynamicPool(page: Page, removedThreads: Set<number>) {
  const allThreadIds = [1, 2, 3, 4, 5, 6]
  await page.route('**/api/v2/roll/eligible-issue-ids*', async (route) => {
    const threadIds = allThreadIds.filter((id) => !removedThreads.has(id))
    await route.fulfill({
      json: {
        die: 6,
        thread_ids: threadIds,
        issue_ids: threadIds.map((id) => id * 10),
        pool_reason: 'ready',
      },
    })
  })
  await page.route('**/api/v2/issues/cards', async (route) => {
    // SAFETY: this fixture route only receives the Roll card batch body, which is a plain object with an `issue_ids` array.
    const body = route.request().postDataJSON() as { issue_ids?: number[] }
    await route.fulfill({ json: stageCards(body.issue_ids ?? []) })
  })
}

test('candidate actions have single meanings and defer optional requests', async ({ page }, info) => {
  const observed = new Set<string>()
  await page.route('**/api/v2/issues/10/comicvine*', async (route) => {
    if (new URL(route.request().url()).searchParams.has('include_related')) observed.add('related')
    await route.fulfill({
      json: {
        comicvine_issue_id: '10',
        series_id: 1,
        series_name: 'Stage Comic 1',
        issue_number: '1',
        name: 'Stage Comic 1',
        story_arcs: [],
        creators: [{ creator_id: 10, name: 'Writer Ten', roles: ['writer'] }],
      },
    })
  })
  await page.route('**/api/v2/creators/summaries*', async (route) => {
    observed.add('creators')
    await route.fulfill({ json: { summaries: {}, coverage: null } })
  })
  await page.route('**/api/v2/issues/10/affinity*', async (route) => {
    observed.add('affinity')
    await route.fulfill({ json: { issue_id: 10, status: 'insufficient_history', estimate: null, contributions: [] } })
  })
  await page.route(/\/api\/v2\/issues\/10$/, async (route) => {
    if (route.request().method() !== 'GET') return route.fallback()
    await route.fulfill({
      json: { id: 10, thread_id: 1, issue_number: '1', status: 'unread' },
    })
  })

  const sheet = await openStageCandidate(page, info.project.name)
  for (const name of ['Read now', 'Stop reading Stage Comic 1', 'Snooze', 'Move to Front']) {
    await expect(sheet.getByRole('button', { name, exact: true })).toBeInViewport({ ratio: 1 })
  }
  await expect(sheet.getByRole('button', { name: 'Read in the reader' })).toHaveCount(0)
  const names = await sheet
    .locator('button:visible')
    .evaluateAll((buttons) => buttons.map((button) => (button.getAttribute('aria-label') || button.textContent || '').trim()))
  expect(names).not.toContain('')
  expect(new Set(names).size).toBe(names.length)

  await sheet.getByRole('button', { name: 'Rate / Mark read' }).click()
  const panel = sheet.getByTestId('comic-issue-rating-editor')
  await expect(panel).toBeFocused()
  await expect(panel).toBeInViewport({ ratio: 1 })
  await expect(sheet.getByRole('button', { name: 'Stop reading Stage Comic 1', exact: true }))
    .toBeInViewport({ ratio: 1 })
  await expect(sheet.getByRole('button', { name: 'Stop reading Stage Comic 1', exact: true }))
    .toBeEnabled()
  await sheet.getByRole('button', { name: 'Stop reading Stage Comic 1', exact: true }).click()
  const stopDialog = page.getByRole('dialog', { name: 'Stop reading this series' })
  await expect(stopDialog).toBeVisible()
  await stopDialog.getByRole('button', { name: 'Cancel' }).click()
  await expect(panel).toBeVisible()
  await panel.getByRole('button', { name: 'Cancel' }).click()
  expect([...observed]).toEqual([])

  await sheet.getByRole('button', { name: 'More', exact: true }).click()
  await expect.poll(() => [...observed].sort()).toEqual(['affinity', 'creators', 'related'])

  await sheet.getByRole('button', { name: 'Read now', exact: true }).click()
  const reader = page.getByTestId('direct-read-issue-panel')
  await expect(reader).toBeVisible()
  await expect(reader).toContainText('Stage Comic 1')
  await expect(reader).toContainText('#1')
})

test('Stop reading shows pending, closes the sheet, updates Candidates, and offers Undo', async ({ page }, info) => {
  const removedThreads = new Set<number>()
  let stopPosts = 0
  let resumePosts = 0
  let releaseStop: (() => void) | undefined
  let stopArrived!: () => void
  const stopRequested = new Promise<void>((resolve) => { stopArrived = resolve })
  const stopGate = new Promise<void>((resolve) => { releaseStop = resolve })
  await installDynamicPool(page, removedThreads)
  await page.route('**/api/v2/queue-exclusions:stopReadingSeries', async (route) => {
    stopPosts += 1
    stopArrived()
    await stopGate
    removedThreads.add(1)
    await route.fulfill({
      json: {
        thread_id: 1,
        scope: 'auto',
        collection_exclusion_id: 11,
        already_stopped: false,
        affected_thread_ids: [1],
        excluded_thread_ids: [1],
        abandoned_issue_ids: [10],
        affected_list_ids: [],
        newly_skipped_entry_count: 0,
        bypassed_prerequisite_ids: [],
      },
    })
  })
  await page.route('**/api/v2/queue-exclusions:resumeReadingSeries', async (route) => {
    resumePosts += 1
    removedThreads.delete(1)
    await route.fulfill({ json: { restored_thread_ids: [1], retained_volume_exclusion: false } })
  })

  const sheet = await openStageCandidate(page, info.project.name)
  await expect(page.getByTestId('roll-candidates-trigger')).toContainText('Comics in this roll (6)')
  await sheet.getByRole('button', { name: 'Stop reading Stage Comic 1', exact: true }).click()
  await page.getByRole('button', { name: 'Stop reading “Stage Comic 1”', exact: true }).click()

  await stopRequested
  await expect(page.getByRole('button', { name: 'Stopping…', exact: true })).toBeDisabled()
  expect(stopPosts).toBe(1)
  await expect(sheet).toBeVisible()
  await expect(page.getByTestId('roll-candidates-trigger')).toContainText('Comics in this roll (6)')
  await expect(page.getByText('Stopped Stage Comic 1.')).toHaveCount(0)

  releaseStop?.()
  await expect(sheet).toHaveCount(0)
  expect(stopPosts).toBe(1)
  await expect(page.getByTestId('roll-candidates-trigger')).toContainText('Comics in this roll (5)')
  await expect(page.getByText('Stopped Stage Comic 1.')).toBeVisible()
  await page.getByRole('button', { name: 'Undo', exact: true }).click()
  await expect.poll(() => resumePosts).toBe(1)
  await expect(page.getByTestId('roll-candidates-trigger')).toContainText('Comics in this roll (6)')
})

test('Mark read shows pending, closes the sheet, updates Candidates, and offers Undo', async ({ page }, info) => {
  const removedThreads = new Set<number>()
  let patchPosts = 0
  let releasePatch: (() => void) | undefined
  let patchArrived!: () => void
  const patchRequested = new Promise<void>((resolve) => { patchArrived = resolve })
  const patchGate = new Promise<void>((resolve) => { releasePatch = resolve })
  await installDynamicPool(page, removedThreads)
  await page.route(/\/api\/v2\/issues\/10$/, async (route) => {
    const request = route.request()
    if (request.method() === 'GET') {
      return route.fulfill({ json: { id: 10, thread_id: 1, issue_number: '1', status: 'unread' } })
    }
    if (request.method() !== 'PATCH') return route.fallback()
    patchPosts += 1
    patchArrived()
    // SAFETY: this fixture route only receives the direct issue PATCH body with optional status and rating fields.
    const body = request.postDataJSON() as { status?: string; rating?: number }
    await patchGate
    const markedUnread = body.status === 'unread'
    if (markedUnread) removedThreads.delete(1)
    else removedThreads.add(1)
    await route.fulfill({
      json: {
        thread: {
          thread_id: 1,
          issues_remaining: markedUnread ? 1 : 0,
          status: markedUnread ? 'active' : 'completed',
          last_rating: body.rating ?? null,
          reading_progress: markedUnread ? '0.0%' : '100.0%',
          next_unread_issue_id: markedUnread ? 10 : null,
        },
        issue: {
          issue_id: 10,
          thread_id: 1,
          thread_title: 'Stage Comic 1',
          issue_number: '1',
          status: markedUnread ? 'unread' : 'read',
          rating: body.rating ?? null,
          mapping_state: 'unmapped',
          has_confirmed_identity: false,
          cover_image_url: null,
        },
        read_event_created: !markedUnread,
        rating_event_created: false,
        replayed: false,
      },
    })
  })

  const sheet = await openStageCandidate(page, info.project.name)
  await expect(page.getByTestId('roll-candidates-trigger')).toContainText('Comics in this roll (6)')
  await sheet.getByRole('button', { name: 'Rate / Mark read' }).click()
  const panel = sheet.getByTestId('comic-issue-rating-editor')
  await panel.getByRole('slider').press('ArrowRight')
  await panel.getByRole('button', { name: 'Mark read & save' }).click()

  await patchRequested
  await expect(panel.getByRole('button', { name: 'Saving…', exact: true })).toBeDisabled()
  expect(patchPosts).toBe(1)
  await expect(sheet).toBeVisible()
  await expect(page.getByTestId('roll-candidates-trigger')).toContainText('Comics in this roll (6)')
  await expect(page.getByText('Marked Stage Comic 1 #1 read.')).toHaveCount(0)

  releasePatch?.()
  await expect(sheet).toHaveCount(0)
  expect(patchPosts).toBe(1)
  await expect(page.getByTestId('roll-candidates-trigger')).toContainText('Comics in this roll (5)')
  await expect(page.getByText('Marked Stage Comic 1 #1 read.')).toBeVisible()
  await page.getByRole('button', { name: 'Undo', exact: true }).click()
  await expect.poll(() => patchPosts).toBe(2)
  await expect(page.getByTestId('roll-candidates-trigger')).toContainText('Comics in this roll (6)')
})
