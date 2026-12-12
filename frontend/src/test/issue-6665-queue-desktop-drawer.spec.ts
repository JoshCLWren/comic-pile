/**
 * #6665: Queue on desktop docks the exact-issue detail as a right-side drawer.
 *
 * One seeded row owns one exact issue. At 1440px the row's exact-issue action
 * opens the shared #6641 detail in the same drawer presentation, showing the
 * exact owned title, and closing restores focus on the initiating control.
 * The phone sheet stays #6643's bottom sheet (covered by
 * issue-6643-queue-phone-sheet.spec.ts).
 */
import { expect, type APIRequestContext } from '@playwright/test'
import { test } from './fixtures'
import {
  apiHeaders,
  installProviderRoutes,
  listIssues,
  providerMetadata,
  signIn,
  type OwnedIssue,
} from './directReadRunSupport'
import { SELECTORS, waitForQueueReady } from './helpers'
import type { ComicVineIssueIntelligence } from '../services/api-comicvine'

const THREAD_TITLE = '6665 Run Alpha Flight'
const EXACT_TITLE = 'Alpha Flight #44: First Flight'
const DESKTOP = { width: 1440, height: 900 }

/** Small opaque SVG so the seeded cover never hits an external image optimizer. */
function coverDataUri(fill: string): string {
  const svg = `<svg xmlns="http://www.w3.org/2000/svg" width="400" height="600"><rect width="400" height="600" fill="${fill}"/></svg>`
  return `data:image/svg+xml;base64,${Buffer.from(svg).toString('base64')}`
}

type SeededRun = { token: string; issue: OwnedIssue }

let run: SeededRun | null = null

function seededRun(): SeededRun {
  if (!run) throw new Error('the #6665 run was not seeded')
  return run
}

async function createThreadWithExactIssue(
  request: APIRequestContext,
  headers: Record<string, string>,
  title: string,
  issueNumber: number,
): Promise<OwnedIssue> {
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
  return owned[0]
}

test.describe.serial('#6665 Queue desktop drawer run', () => {
  test('seeds one series with one exact issue', async ({ request }) => {
    const suffix = `${Date.now()}_${process.pid}`
    const username = `qs6665_${suffix}`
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

    // Settle the reading session so the Queue surface does not log an expected
    // bootstrap 404 as a browser console error.
    const session = await request.post('/api/v2/readingSessions', {
      headers,
      data: { timezone: 'America/Chicago' },
    })
    expect(session.ok(), await session.text()).toBeTruthy()

    const issue = await createThreadWithExactIssue(request, headers, THREAD_TITLE, 44)
    run = { token, issue }
  })

  test('opens the exact issue in a right-side drawer at 1440px and restores focus on close', async ({ page }) => {
    const shared = seededRun()
    await page.setViewportSize(DESKTOP)
    // Geometry assertions measure the settled panel, not its entry animation.
    await page.emulateMedia({ reducedMotion: 'reduce' })
    await signIn(page, shared.token)
    await installProviderRoutes(page, new Map<number, { metadata: ComicVineIssueIntelligence }>([
      [shared.issue.id, {
        metadata: providerMetadata('44', {
          series_name: 'Alpha Flight',
          publisher: 'Marvel',
          name: EXACT_TITLE,
          image_url: coverDataUri('#7f1d1d'),
        }),
      }],
    ]))

    await page.goto('/queue', { waitUntil: 'domcontentloaded' })
    await waitForQueueReady(page)

    const row = page.locator(SELECTORS.threadList.threadItem).filter({ hasText: THREAD_TITLE })
    await expect(row).toBeVisible()
    const opener = row.getByRole('button', { name: 'Read & Rate', exact: true })
    await opener.click()

    const drawer = page.getByTestId('queue-issue-sheet')
    await expect(drawer).toBeVisible()
    await expect(drawer.getByTestId('direct-read-issue-title')).toHaveText(EXACT_TITLE)
    await expect(drawer.getByTestId('direct-read-series-publisher')).toHaveText('Alpha Flight · Marvel · #44')

    // The same detail docks to the right edge and spans the viewport height.
    const box = await drawer.boundingBox()
    expect(box).not.toBeNull()
    if (!box) throw new Error('the desktop drawer has no layout box')
    expect(Math.abs(box.x + box.width - DESKTOP.width)).toBeLessThanOrEqual(1)
    expect(box.x).toBeGreaterThan(DESKTOP.width / 2)
    expect(Math.abs(box.y)).toBeLessThanOrEqual(1)
    expect(Math.abs(box.height - DESKTOP.height)).toBeLessThanOrEqual(1)

    await drawer.getByRole('button', { name: 'Close modal' }).click()

    await expect(drawer).toHaveCount(0)
    await expect(opener).toBeFocused()
  })
})
