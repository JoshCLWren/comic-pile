/**
 * #6666: after a cover repair removes the opened Queue row from the Missing
 * covers filter, closing the phone sheet restores focus and scroll to the
 * nearest surviving neighbour instead of the removed origin row.
 *
 * The fixture is the #6643 phone Queue with the Missing covers browse filter
 * active. The middle row's issue is confirmed-mapped with no persisted cover,
 * so the sheet shows the exact-ID Refresh cover repair. The refresh call is
 * intercepted to complete successfully, and the following Queue list read is
 * fulfilled without the repaired thread — the server truth once a real
 * refresh persists the cover. The sheet must stay open and closable, the
 * filter must stay on Missing covers, and Close must land focus/scroll on
 * the following neighbour row.
 */
import { expect, type APIRequestContext } from '@playwright/test'
import { test } from './fixtures'
import {
  apiHeaders,
  installProviderRoutes,
  listIssues,
  press,
  providerMetadata,
  signIn,
  type OwnedIssue,
} from './directReadRunSupport'
import { SELECTORS, waitForQueueReady } from './helpers'

const SEARCH_TERM = '6666 Run'
const MIDDLE_TITLE = 'Middle Row'
const AFTER_TITLE = 'After Row'

/** Small opaque SVG so the repaired cover never hits an external optimizer. */
function coverDataUri(fill: string): string {
  const svg = `<svg xmlns="http://www.w3.org/2000/svg" width="400" height="600"><rect width="400" height="600" fill="${fill}"/></svg>`
  return `data:image/svg+xml;base64,${Buffer.from(svg).toString('base64')}`
}

type SeededThread = { threadId: number; issue: OwnedIssue }
type SeededRun = {
  token: string
  middle: SeededThread
  afterThreadId: number
}

let run: SeededRun | null = null

function seededRun(): SeededRun {
  if (!run) throw new Error('the #6666 run was not seeded')
  return run
}

async function createThreadWithExactIssue(
  request: APIRequestContext,
  headers: Record<string, string>,
  title: string,
  issueNumber: number,
): Promise<SeededThread> {
  const created = await request.post('/api/v2/threads', {
    headers,
    data: { title, issues_remaining: 1 },
  })
  expect(created.ok(), await created.text()).toBeTruthy()
  // SAFETY: the ok assertion above checked thread creation succeeded, and this helper reads only the created thread's numeric id.
  const thread = (await created.json()) as { id: number }
  const issues = await request.post(`/api/v2/threads/${thread.id}/issues`, {
    headers,
    data: { issue_range: `${issueNumber}-${issueNumber}` },
  })
  expect(issues.ok(), await issues.text()).toBeTruthy()
  const owned = await listIssues(request, headers, thread.id)
  expect(owned).toHaveLength(1)
  return { threadId: thread.id, issue: owned[0] }
}

test.describe.serial('#6666 Queue cover-repair neighbour restore run', () => {
  test('seeds five missing-cover rows with a confirmed middle issue', async ({ request }) => {
    const suffix = `${Date.now()}_${process.pid}`
    const username = `qs6666_${suffix}`
    const password = 'TestPass123!'
    const registered = await request.post('/api/v2/auth/register', {
      data: { username, email: `${username}@example.com`, password },
    })
    expect(registered.ok(), await registered.text()).toBeTruthy()
    const loggedIn = await request.post('/api/v2/auth/login', { data: { username, password } })
    expect(loggedIn.ok(), await loggedIn.text()).toBeTruthy()
    // SAFETY: the ok assertion above checked login succeeded, and this test reads only the access_token field from its response body.
    const { access_token: token } = (await loggedIn.json()) as { access_token: string }
    const headers = await apiHeaders(request, token)

    // A sessionless reader legitimately gets 404 from the read-only bootstrap
    // projection, but the browser logs that response as a console error. This
    // fixture starts the real reading session so the run exercises the settled
    // Queue surface without expected-failure allowances.
    const session = await request.post('/api/v2/readingSessions', {
      headers,
      data: { timezone: 'America/Chicago' },
    })
    expect(session.ok(), await session.text()).toBeTruthy()

    // Creation order is the filtered order: two rows above the repaired
    // middle row keep the open below the fold, and the After row is the
    // nearest surviving neighbour below it.
    await createThreadWithExactIssue(request, headers, `${SEARCH_TERM} Before One`, 1)
    await createThreadWithExactIssue(request, headers, `${SEARCH_TERM} Before Two`, 2)
    const middle = await createThreadWithExactIssue(request, headers, `${SEARCH_TERM} ${MIDDLE_TITLE}`, 7)
    const after = await createThreadWithExactIssue(request, headers, `${SEARCH_TERM} ${AFTER_TITLE}`, 44)
    await createThreadWithExactIssue(request, headers, `${SEARCH_TERM} Tail Row`, 84)

    // A confirmed identity with no persisted cover is the one state that
    // offers the exact-ID Refresh cover repair inside the sheet (#6203).
    const confirmed = await request.post(`/api/v2/comicvine/issues/${middle.issue.id}/identity:confirm`, {
      headers,
      data: { comicvine_issue_id: 6666001 },
    })
    expect(confirmed.ok(), await confirmed.text()).toBeTruthy()

    run = { token, middle, afterThreadId: after.threadId }
  })

  test('repairs the middle row out of Missing covers, then closes onto the next neighbour', async ({ page }) => {
    const shared = seededRun()
    await page.setViewportSize({ width: 390, height: 844 })
    await signIn(page, shared.token)
    await installProviderRoutes(page, new Map([
      [shared.middle.issue.id, {
        metadata: providerMetadata('7', {
          series_name: 'Middle',
          publisher: 'Marvel',
          name: 'Middle #7: Repaired Cover',
          image_url: coverDataUri('#7f1d1d'),
        }),
      }],
    ]))

    // The repair completes, and every later Queue list read reflects the
    // persisted cover: the repaired thread no longer matches Missing covers.
    let repaired = false
    await page.route(/\/api\/v2\/comicvine\/issues\/\d+\/metadata:refresh/, async (route) => {
      repaired = true
      await route.fulfill({
        json: {
          outcome: 'complete',
          refreshed: true,
          comicvine_issue_id: '6666001',
          retry_after_seconds: null,
        },
      })
    })
    await page.route('**/api/v2/threads*', async (route) => {
      const request = route.request()
      const url = new URL(request.url())
      // SAFETY: the filter below only narrows the documented thread list payload; ids are numeric thread ids from that response.
      const isThreadList = request.method() === 'GET' && url.pathname === '/api/v2/threads'
      if (!isThreadList || !repaired) {
        await route.continue()
        return
      }
      const response = await route.fetch()
      type ThreadListPayload = { threads?: Array<{ id?: number }>; filtered_count?: number; active_count?: number }
      // SAFETY: the ok status from the fetched response gates parsing the documented list payload shape.
      const payload = (await response.json()) as ThreadListPayload
      const threads = payload.threads ?? []
      const kept = threads.filter((thread) => thread.id !== shared.middle.threadId)
      const removed = threads.length - kept.length
      if (removed > 0) {
        payload.threads = kept
        if (typeof payload.filtered_count === 'number') payload.filtered_count -= removed
        if (typeof payload.active_count === 'number') payload.active_count -= removed
      }
      await route.fulfill({
        status: response.status(),
        headers: { 'content-type': 'application/json' },
        body: JSON.stringify(payload),
      })
    })

    await page.goto('/queue', { waitUntil: 'domcontentloaded' })
    await waitForQueueReady(page)

    const missingCovers = page.getByRole('button', { name: 'Missing covers' })
    await missingCovers.click()
    await expect(missingCovers).toHaveAttribute('aria-pressed', 'true')

    const middleRow = page.locator(SELECTORS.threadList.threadItem).filter({ hasText: MIDDLE_TITLE })
    const afterRow = page.locator(SELECTORS.threadList.threadItem).filter({ hasText: AFTER_TITLE })
    await expect(middleRow).toBeVisible()
    await expect(afterRow).toBeVisible()

    const root = page.locator('#root')
    const scrollTop = () => root.evaluate((element) => element.scrollTop)
    const middleAnchor = page.locator(`[data-scroll-anchor="thread-${shared.middle.threadId}"]`)
    const afterAnchor = page.locator(`[data-scroll-anchor="thread-${shared.afterThreadId}"]`)
    const sheet = page.getByTestId('queue-issue-sheet')

    const middleOpen = middleRow.getByRole('button', { name: 'Read & Rate', exact: true })
    await middleOpen.scrollIntoViewIfNeeded()
    await expect.poll(scrollTop).toBeGreaterThan(0)
    const originAnchorTop = await middleAnchor.evaluate((element) => element.getBoundingClientRect().top)

    await middleOpen.click()
    await expect(sheet).toBeVisible()
    await expect(sheet.getByTestId('direct-read-issue-title')).toHaveText('Middle #7: Repaired Cover')

    // The exact-ID cover repair completes inside the drawer.
    await press(sheet.getByTestId('comic-mapping-refresh-cover'))
    await expect.poll(() => repaired).toBe(true)
    await expect(sheet.getByTestId('comic-mapping-action')).toContainText('ComicVine details refreshed.')

    // The repaired row leaves the Missing covers filter while the drawer
    // stays open, and the filter itself is not reset.
    await expect(middleRow).toHaveCount(0)
    await expect(sheet).toBeVisible()
    await expect(missingCovers).toHaveAttribute('aria-pressed', 'true')

    const afterOpen = afterRow.getByRole('button', { name: 'Read & Rate', exact: true })
    await sheet.getByRole('button', { name: 'Close modal' }).click()
    await expect(sheet).toHaveCount(0)

    await expect(missingCovers).toHaveAttribute('aria-pressed', 'true')
    await expect(afterOpen).toBeFocused()
    // Scroll lands on the surviving neighbour at the origin row's offset,
    // not one row further down at the raw saved offset.
    await expect
      .poll(async () => {
        const top = await afterAnchor.evaluate((element) => element.getBoundingClientRect().top)
        return Math.abs(top - originAnchorTop)
      })
      .toBeLessThan(24)
  })
})
