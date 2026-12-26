/**
 * Issue #2104: normal Roll, Thread detail, and Reading List use must not
 * request the deleted readiness product surface.
 *
 * A 404 from those paths is not acceptable proof. The request must not occur.
 */
import { expect, type Page } from '@playwright/test'
import { test } from './fixtures'
import { createThread, getAuthToken, gotoRollPage, waitForRollPageReady } from './helpers'
import { createReadingList } from './cbl-replace-review.fixtures'

const REMOVED_PATH_PATTERN =
  /\/(?:api\/)?v1\/continuity\/(?:readiness|chains)(?:\?|$)|\/(?:api\/)?v1\/continuity-plans\/[^/]+\/readiness(?:\?|$)/

async function getIssueIds(page: Page, token: string | null, threadId: number): Promise<number[]> {
  const headers: Record<string, string> = {}
  if (token) {
    headers.Authorization = `Bearer ${token}`
  }
  const response = await page.request.get(`/api/v2/threads/${threadId}/issues`, { headers })
  expect(response.ok(), `issue list failed: ${await response.text()}`).toBeTruthy()
  // SAFETY: the test reads only the issue ids the assertion depends on
  const data = (await response.json()) as { issues: Array<{ id: number }> }
  expect(data.issues.length).toBeGreaterThan(0)
  return data.issues.map((issue) => issue.id)
}

function attachReadinessProbe(page: Page): string[] {
  const hits: string[] = []
  page.on('request', (request) => {
    const url = request.url()
    if (REMOVED_PATH_PATTERN.test(url)) {
      hits.push(url)
    }
  })
  return hits
}

test.describe('Issue #2104 zero readiness network requests', () => {
  test('Roll, Thread detail, and Reading Lists never request deleted readiness paths', async ({
    authenticatedPage,
  }) => {
    const page = authenticatedPage
    const hits = attachReadinessProbe(page)
    const token = await getAuthToken(page)

    const thread = await createThread(page, {
      title: 'Zero Readiness Series',
      issues_remaining: 2,
      total_issues: 2,
    })
    const issueIds = await getIssueIds(page, token, thread.id)


    const listId = await createReadingList(
      page,
      'Zero Readiness List',
      'Reading List that replaced the retired Reading Plan (#3678)',
      [issueIds[0]],
    )

    await gotoRollPage(page)
    await waitForRollPageReady(page)
    await page.locator('#main-die-3d').click()
    await page.getByRole('button', { name: 'Read it', exact: true }).click()
    await expect(page.locator('#rating-input')).toBeVisible({ timeout: 15000 })

    await page.goto(`/thread/${thread.id}`, { waitUntil: 'domcontentloaded' })
    await expect(page.getByRole('heading', { name: 'Zero Readiness Series' })).toBeVisible()

    await page.goto(`/reading-lists/${listId}`, { waitUntil: 'domcontentloaded' })
    await expect(page.getByRole('textbox', { name: 'Name', exact: true })).toHaveValue('Zero Readiness List')
    await expect(
      page.getByRole('list', { name: 'Custom list ordered issues' }),
    ).toContainText('Zero Readiness Series')

    expect(hits, `deleted readiness paths were requested: ${hits.join(', ')}`).toEqual([])
  })
})
