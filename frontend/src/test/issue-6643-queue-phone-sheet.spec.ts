/**
 * #6643: Queue on phones opens one exact issue in a shared sheet.
 *
 * Two seeded series each own one exact issue. At 390px the cover gallery stays
 * the browsing surface and the row's exact-issue action opens the shared #6641
 * detail in the standard phone sheet. One sheet closes with the Close control
 * and the other with browser Back; both must return the reader to the same
 * filter, scroll anchor and initiating row control.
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

const SEARCH_TERM = '6643 Run'
const ALPHA_TITLE = 'Alpha Flight'
const FANTASTIC_TITLE = 'Fantastic Four'

/** Small opaque SVG per issue so the two covers are visibly and verifiably distinct. */
function coverDataUri(fill: string): string {
  const svg = `<svg xmlns="http://www.w3.org/2000/svg" width="400" height="600"><rect width="400" height="600" fill="${fill}"/></svg>`
  return `data:image/svg+xml;base64,${Buffer.from(svg).toString('base64')}`
}

type SeededRun = {
  token: string
  alphaIssue: OwnedIssue
  fantasticIssue: OwnedIssue
}

let run: SeededRun | null = null

function seededRun(): SeededRun {
  if (!run) throw new Error('the #6643 run was not seeded')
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

test.describe.serial('#6643 Queue phone sheet run', () => {
  test('seeds six filtered series, including one exact issue for each cover', async ({ request }) => {
    const suffix = `${Date.now()}_${process.pid}`
    const username = `qs6643_${suffix}`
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

    // Filler rows keep the target rows below the fold so "nonzero scroll" is a
    // real browser position, not a synthetic one.
    for (let index = 0; index < 4; index += 1) {
      const filler = await request.post('/api/v2/threads', {
        headers,
        data: { title: `${SEARCH_TERM} ${index + 1}`, issues_remaining: 1 },
      })
      expect(filler.ok(), await filler.text()).toBeTruthy()
    }
    const alphaIssue = await createThreadWithExactIssue(request, headers, `${SEARCH_TERM} ${ALPHA_TITLE}`, 44)
    const fantasticIssue = await createThreadWithExactIssue(request, headers, `${SEARCH_TERM} ${FANTASTIC_TITLE}`, 84)

    run = { token, alphaIssue, fantasticIssue }
  })

  test('opens each exact issue in the phone sheet and returns to filter, scroll and row focus', async ({ page }) => {
    const shared = seededRun()
    await page.setViewportSize({ width: 390, height: 844 })
    await signIn(page, shared.token)
    await installProviderRoutes(page, new Map<number, { metadata: ComicVineIssueIntelligence }>([
      [shared.alphaIssue.id, {
        metadata: providerMetadata('44', {
          series_name: ALPHA_TITLE,
          publisher: 'Marvel',
          name: 'Alpha Flight #44: First Flight',
          image_url: coverDataUri('#7f1d1d'),
        }),
      }],
      [shared.fantasticIssue.id, {
        metadata: providerMetadata('84', {
          series_name: FANTASTIC_TITLE,
          publisher: 'Marvel',
          name: 'Fantastic Four #84: Turning Point',
          image_url: coverDataUri('#1e3a8a'),
        }),
      }],
    ]))

    await page.goto('/queue', { waitUntil: 'domcontentloaded' })
    await waitForQueueReady(page)

    // Start with a filter that keeps both seeded rows.
    const search = page.getByRole('textbox', { name: 'Search series' })
    await search.fill(SEARCH_TERM)
    await search.press('Enter')
    const alphaRow = page.locator(SELECTORS.threadList.threadItem).filter({ hasText: ALPHA_TITLE })
    const fantasticRow = page.locator(SELECTORS.threadList.threadItem).filter({ hasText: FANTASTIC_TITLE })
    await expect(alphaRow).toBeVisible()
    await expect(fantasticRow).toBeVisible()

    const root = page.locator('#root')
    const scrollTop = () => root.evaluate((element) => element.scrollTop)
    const sheet = page.getByTestId('queue-issue-sheet')

    // ── Close control path ──
    const alphaOpen = alphaRow.getByRole('button', { name: 'Read & Rate', exact: true })
    await alphaOpen.scrollIntoViewIfNeeded()
    const alphaScroll = await scrollTop()
    expect(alphaScroll).toBeGreaterThan(0)
    await alphaOpen.click()
    await expect(sheet).toBeVisible()
    await expect(sheet.getByTestId('direct-read-issue-title')).toHaveText('Alpha Flight #44: First Flight')
    await expect(sheet.getByTestId('direct-read-series-publisher')).toHaveText('Alpha Flight · Marvel · #44')
    const alphaCover = await sheet.getByTestId('direct-read-issue-cover').locator('img').getAttribute('src')
    expect(alphaCover).toBeTruthy()

    await sheet.getByRole('button', { name: 'Close modal' }).click()
    await expect(sheet).toHaveCount(0)
    await expect(search).toHaveValue(SEARCH_TERM)
    expect(await scrollTop()).toBe(alphaScroll)
    await expect(alphaOpen).toBeFocused()

    // ── Browser Back path ──
    const fantasticOpen = fantasticRow.getByRole('button', { name: 'Read & Rate', exact: true })
    await fantasticOpen.scrollIntoViewIfNeeded()
    const fantasticScroll = await scrollTop()
    expect(fantasticScroll).toBeGreaterThan(0)
    await fantasticOpen.click()
    await expect(sheet).toBeVisible()
    await expect(sheet.getByTestId('direct-read-issue-title')).toHaveText('Fantastic Four #84: Turning Point')
    await expect(sheet.getByTestId('direct-read-series-publisher')).toHaveText('Fantastic Four · Marvel · #84')
    const fantasticCover = await sheet.getByTestId('direct-read-issue-cover').locator('img').getAttribute('src')
    expect(fantasticCover).toBeTruthy()
    expect(fantasticCover).not.toBe(alphaCover)

    await page.goBack()
    await expect(sheet).toHaveCount(0)
    await expect(search).toHaveValue(SEARCH_TERM)
    expect(await scrollTop()).toBe(fantasticScroll)
    await expect(fantasticOpen).toBeFocused()
  })
})
