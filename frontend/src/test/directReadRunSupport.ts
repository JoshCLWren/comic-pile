/**
 * Shared harness for the #6641 cover-forward direct-read Chromium spec.
 *
 * One seeded run (thread, issues, blocked thread) is reused by the serial
 * cases so the same exact issue id can be compared across Queue and Roll, and
 * provider/identity/card reads are intercepted per issue id so every degraded
 * state is attributable to one comic.
 */
import { expect, type APIRequestContext, type Locator, type Page, type Route } from '@playwright/test'
import {
  gotoRollPage,
  rollPoolThreadByTitle,
  SELECTORS,
  waitForQueueReady,
} from './helpers'
import { openRollCandidates } from './rollCandidates'
import type { ComicVineIssueIntelligence } from '../services/api-comicvine'

export const THREAD_TITLE = 'Direct Read Run'
export const UNRELATED_TITLE = 'Unrelated Run'
export const BLOCKED_TITLE = 'Blocked Run'
export const BLOCKER_TITLE = 'Blocker Run'

/** Small opaque SVG so the cover never hits an external image optimizer. */
const COVER_DATA_URI = (() => {
  const svg = '<svg xmlns="http://www.w3.org/2000/svg" width="400" height="600"><rect width="400" height="600" fill="#334155"/></svg>'
  return `data:image/svg+xml;base64,${Buffer.from(svg).toString('base64')}`
})()

export type OwnedIssue = { id: number; issue_number: string; status: string }

export type SharedRun = {
  token: string
  threadId: number
  issues: OwnedIssue[]
  unrelatedThreadId: number
  unrelatedIssueId: number
  blockedThreadId: number
  blockedIssueId: number
  blockerThreadId: number
  blockerIssueId: number
}

let run: SharedRun | null = null

export function setSharedRun(value: SharedRun): void {
  run = value
}

export function sharedRun(): SharedRun {
  if (!run) throw new Error('the shared run was not seeded')
  return run
}

export function providerMetadata(
  issueNumber: string,
  overrides: Partial<ComicVineIssueIntelligence> = {},
): ComicVineIssueIntelligence {
  return {
    comicvine_issue_id: `55${issueNumber}`,
    comicvine_url: null,
    series_name: 'Saga',
    series_id: 12,
    publisher: 'Image Comics',
    issue_number: issueNumber,
    name: `Chapter ${issueNumber}`,
    description: 'A marriage under fire.',
    image_url: COVER_DATA_URI,
    cover_date: '2024-01-01',
    store_date: null,
    creators: [{ creator_id: null, name: 'Fiona Staples', roles: ['artist', 'cover'] }],
    story_arcs: [],
    metadata_status: 'complete',
    ...overrides,
  }
}

/* ------------------------------------------------------------------ */
/* Real-backend seeding                                                */
/* ------------------------------------------------------------------ */

async function csrfFor(request: APIRequestContext, token: string): Promise<string> {
  const response = await request.get('/api/v2/auth/csrf', {
    headers: { Authorization: `Bearer ${token}` },
  })
  expect(response.ok(), await response.text()).toBeTruthy()
  // SAFETY: the ok assertion above checked the CSRF endpoint succeeded, and this helper reads only its csrf_token field.
  const data = (await response.json()) as { csrf_token: string }
  return data.csrf_token
}

export async function apiHeaders(
  request: APIRequestContext,
  token: string,
): Promise<Record<string, string>> {
  return {
    Authorization: `Bearer ${token}`,
    'Content-Type': 'application/json',
    'X-CSRF-Token': await csrfFor(request, token),
  }
}

export async function createThreadWithIssues(
  request: APIRequestContext,
  headers: Record<string, string>,
  title: string,
  count: number,
): Promise<number> {
  const created = await request.post('/api/v2/threads', {
    headers,
    data: { title, issues_remaining: count },
  })
  expect(created.ok(), await created.text()).toBeTruthy()
  // SAFETY: the ok assertion above checked thread creation succeeded, and this helper reads only the created thread's numeric id.
  const thread = (await created.json()) as { id: number }
  const issues = await request.post(`/api/v2/threads/${thread.id}/issues`, {
    headers,
    data: { issue_range: `1-${count}` },
  })
  expect(issues.ok(), await issues.text()).toBeTruthy()
  return thread.id
}

export async function listIssues(
  request: APIRequestContext,
  headers: Record<string, string>,
  threadId: number,
): Promise<OwnedIssue[]> {
  const response = await request.get(`/api/v2/threads/${threadId}/issues`, { headers })
  expect(response.ok(), await response.text()).toBeTruthy()
  // SAFETY: the ok assertion above checked the thread-issues list succeeded, and this helper reads only its issues array (id, issue_number, status).
  const data = (await response.json()) as { issues: OwnedIssue[] }
  return data.issues
}

/* ------------------------------------------------------------------ */
/* UI helpers                                                         */
/* ------------------------------------------------------------------ */

export async function signIn(page: Page, token: string): Promise<void> {
  await page.addInitScript((value: string) => {
    localStorage.setItem('auth_token', value)
    // SAFETY: the app bootstrap reads only __COMIC_PILE_ACCESS_TOKEN from window, and this test sets only that string property.
    const tokenWindow = window as Window & { __COMIC_PILE_ACCESS_TOKEN?: string }
    tokenWindow.__COMIC_PILE_ACCESS_TOKEN = value
  }, token)
}

export async function openQueueManualRead(page: Page, title: string): Promise<Locator> {
  await page.goto('/queue', { waitUntil: 'domcontentloaded' })
  await waitForQueueReady(page)
  const row = page.locator(SELECTORS.threadList.threadItem).filter({ hasText: title })
  await row.getByRole('button', { name: 'Read & Rate', exact: true }).click()
  const panel = page.getByTestId('direct-read-issue-panel')
  await expect(panel).toBeVisible()
  return panel
}

export async function openRollManualRead(page: Page, title: string): Promise<Locator> {
  await gotoRollPage(page)
  await openRollCandidates(page)
  await rollPoolThreadByTitle(page, title).click()
  const sheet = page.getByTestId('roll-candidate-actions-modal')
  await expect(sheet).toBeVisible()
  await sheet.getByRole('button', { name: 'Read in the reader' }).first().click()
  const panel = page.getByTestId('direct-read-issue-panel')
  await expect(panel).toBeVisible()
  return panel
}

/**
 * Activate an in-panel control by keyboard; the queue card's link shell can
 * paint over pointer targets even while the control stays focusable.
 */
export async function press(locator: Locator): Promise<void> {
  await locator.focus()
  await locator.press('Enter')
}

/** Pick one exact owned issue from the panel's opt-in browse picker. */
export async function selectOwnedIssue(page: Page, number: string): Promise<void> {
  await press(page.getByRole('link', { name: 'Choose another owned issue' }).or(
    page.getByRole('button', { name: 'Choose another owned issue' }),
  ))
  const picker = page.getByTestId('direct-read-issue-picker')
  await press(picker.getByRole('button', { name: new RegExp(`#${number} \\(`) }).first())
  await expect(picker).toHaveCount(0)
}

export async function readEvidence(panel: Locator) {
  return {
    title: await panel.getByTestId('direct-read-issue-title').innerText(),
    series: await panel.getByTestId('direct-read-series-publisher').innerText(),
    summary: await panel.getByTestId('comic-summary').innerText(),
  }
}

/* ------------------------------------------------------------------ */
/* Scoped provider/card interception                                  */
/* ------------------------------------------------------------------ */

type ProviderFixture = { metadata: ComicVineIssueIntelligence | null; failFirst?: boolean }

/**
 * Answer the exact-issue intelligence read per issue id. Returns the observed
 * issue ids so a retry can be proven scoped to one comic.
 */
export async function installProviderRoutes(
  page: Page,
  fixtures: Map<number, ProviderFixture>,
): Promise<number[]> {
  const requests: number[] = []
  const failed = new Set<number>()
  const handler = async (route: Route) => {
    const request = route.request()
    if (request.method() !== 'GET') return route.continue()
    const match = new URL(request.url()).pathname.match(/\/issues\/(\d+)\/comicvine$/)
    if (!match) return route.continue()
    const issueId = Number(match[1])
    requests.push(issueId)
    const fixture = fixtures.get(issueId)
    if (fixture == null) return route.fulfill({ json: null })
    if (fixture.failFirst && !failed.has(issueId)) {
      failed.add(issueId)
      return route.fulfill({ status: 400, json: { detail: 'provider offline' } })
    }
    return route.fulfill({ json: fixture.metadata })
  }
  await page.route('**/api/v2/issues/*/comicvine*', handler)
  return requests
}

/** Fail the first single-issue card batch for `issueId`; collect those batches. */
export async function installCardsFailureOnce(
  page: Page,
  issueId: number,
): Promise<number[][]> {
  const singleIssueBatches: number[][] = []
  let failed = false
  await page.route('**/api/v2/issues/cards', async (route) => {
    // SAFETY: Playwright route body is the JSON sent by the app under test, and this intercept targets the cards batch that posts its typed issue_ids array.
    const body = route.request().postDataJSON() as { issue_ids?: number[] }
    const ids = body.issue_ids ?? []
    if (ids.length === 1) singleIssueBatches.push(ids)
    if (!failed && ids.length === 1 && ids[0] === issueId) {
      failed = true
      return route.fulfill({ status: 400, json: { detail: 'cards offline' } })
    }
    return route.continue()
  })
  return singleIssueBatches
}
