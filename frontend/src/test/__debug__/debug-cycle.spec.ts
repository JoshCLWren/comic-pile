import { expect } from '@playwright/test'
import { test } from '../fixtures'
import { createThread, getFirstIssueId, waitForQueueReady } from '../helpers'
import {
  availableBoundary,
  blockedRecoveryBoundary,
  createRecoveryJourneyState,
  syntheticIssueCard,
  SYNTHETIC_LIST_NAME,
  SYNTHETIC_SERIES,
} from '../recoveryJourneyFixtures'
import { installRecoveryJourneyApi } from '../recoveryJourneyApi'

test('debug cycle repair', async ({ authenticatedPage: page }) => {
  const suffix = `${Date.now()}`
  const seriesTitle = `${SYNTHETIC_SERIES} ${suffix}`
  const thread = await createThread(page, { title: seriesTitle, issues_remaining: 1, issue_range: '3' })
  const issueId = await getFirstIssueId(page, thread.id)
  const state = createRecoveryJourneyState()
  state.boundaries[thread.id] = blockedRecoveryBoundary({
    threadId: thread.id,
    issueId,
    issueNumber: '3',
    seriesTitle,
    reason: 'Dependency cycle detected in the stored ordering rules',
    summary: `Waiting on ${seriesTitle} #3: a stored ordering rule forms a cycle`,
  })
  state.cards[issueId] = syntheticIssueCard({
    issueId,
    threadId: thread.id,
    threadTitle: seriesTitle,
    issueNumber: '3',
  })
  state.graph = {
    status: 'cycle',
    cycles: [
      {
        message: `${seriesTitle} #3 starts a loop through 1 ordering steps.`,
        edges: [
          {
            kind: 'strict_order',
            origin: 'reading_list',
            list_id: 5151,
            list_name: SYNTHETIC_LIST_NAME,
            prerequisite_id: null,
            source: { issue_id: issueId, issue_number: '3', series_title: seriesTitle, thread_id: thread.id },
            target: { issue_id: 9201, issue_number: '1', series_title: 'Synthetic Companion', thread_id: 9200 },
          },
        ],
      },
    ],
    cyclic_issue_ids: [issueId, 9201],
    repairs: [
      {
        action: 'remove_list_constraint',
        label: `Remove the ${SYNTHETIC_LIST_NAME} order rule`,
        detail: 'Only the stored ordering rule is removed; reads, ratings and history stay.',
        list_id: 5151,
        issue_id: null,
        prerequisite_id: null,
      },
    ],
    affected_lists: [],
    affected_threads: [],
    unresolved_reference_count: 0,
  }
  await installRecoveryJourneyApi(page, state)

  page.on('request', (r) => {
    if (r.url().includes('reading-graph/repairs')) console.log('REPAIR REQUEST:', r.method(), r.postData() ?? '(no body)')
  })

  await page.goto('/queue')
  await waitForQueueReady(page)
  const problem = page.getByTestId('reading-graph-problem')
  await expect(problem).toBeVisible()
  const repair = problem.getByRole('button', { name: new RegExp(`Remove the ${SYNTHETIC_LIST_NAME} order rule`) })
  await expect(repair).toBeVisible()

  await repair.focus()
  await page.keyboard.press('Enter')
  await expect(problem).toContainText('Nothing is saved yet.')
  console.log('STATE after keyboard preview:', JSON.stringify({ previews: state.repairPreviews, applies: state.repairApplies }))
  await problem.getByRole('button', { name: 'Cancel' }).click()

  await repair.click()
  await expect(problem.getByRole('button', { name: 'Apply repair' })).toBeVisible()
  await problem.getByRole('button', { name: 'Apply repair' }).click()
  await page.waitForTimeout(1000)
  console.log('STATE after apply:', JSON.stringify({ previews: state.repairPreviews, applies: state.repairApplies }))
  console.log('GRAPH STATUS NOW:', state.graph.status)
  expect(true).toBe(true)
})