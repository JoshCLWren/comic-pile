/**
 * Issue #5998: personal creator analytics on the selected Roll issue.
 *
 * Browser contract exercised here:
 * 1. The rating view shows credited creator names, roles, personal average,
 *    rated count and read-unrated count from one bounded summaries request.
 * 2. "Other comics you rated" is a lazy expansion: no creator-detail or
 *    issue-card request is made until the reader opens it, then exactly one
 *    bounded detail request and one shared issue-card batch load the examples.
 * 3. Examples exclude the currently selected issue, link to the canonical
 *    creator detail and exact issue rows, and never trigger provider metadata
 *    fetches or read/rate writes.
 * 4. Back from the example detail row or the creator page restores the same
 *    pending rating view without another roll.
 * 5. The same contract holds on desktop and phone widths without overflow.
 */
import { expect, type Page, type Route } from '@playwright/test'
import type { ComicVineIssueIntelligence } from '../services/api-comicvine'
import type { CreatorDetailResponse } from '../services/api-creators'
import type { CreatorSummariesResponse } from '../services/creatorsApi'
import type { IssueCard } from '../services/issueCardsApi'
import { test } from './fixtures'
import { authHeaders, createThread, gotoRollPage } from './helpers'

const DESKTOP_VIEWPORT = { width: 1280, height: 900 }
const PHONE_VIEWPORT = { width: 390, height: 844 }
const CREATOR_KEY = 'creator:700'
const CREATOR_NAME = 'Linked Creator'

type IssueRow = { id: number; issue_number: string }
type ObservedRequest = { method: string; url: string }

function baseIntelligence(overrides: Partial<ComicVineIssueIntelligence> = {}): ComicVineIssueIntelligence {
  return {
    comicvine_issue_id: '5998',
    comicvine_url: null,
    series_name: 'Creator Analytics Series',
    series_id: 5998,
    issue_number: '1',
    name: 'Selected Issue',
    description: 'The selected Roll issue.',
    image_url: null,
    cover_date: null,
    store_date: null,
    creators: [{ creator_id: 700, name: CREATOR_NAME, roles: ['writer'] }],
    story_arcs: [],
    ...overrides,
  }
}

function summariesPayload(): CreatorSummariesResponse {
  return {
    summaries: {
      [CREATOR_KEY]: {
        canonical_creator_key: CREATOR_KEY,
        display_name: CREATOR_NAME,
        normalized_roles: ['writer'],
        average_rating: 4.5,
        ratings_count: 4,
        read_unrated_count: 3,
        upcoming_count: 2,
      },
    },
    coverage: {
      rated_issues_total: 4,
      rated_issues_with_creator_metadata: 4,
      ratings_complete: true,
      read_unrated_issues_total: 3,
      read_unrated_issues_with_creator_metadata: 3,
      read_unrated_complete: true,
      unread_issues_total: 2,
      unread_issues_with_creator_metadata: 2,
      upcoming_complete: true,
    },
  }
}

function detailPayload(
  currentIssueId: number,
  examples: IssueRow[],
  threadId: number,
  threadTitle: string,
): CreatorDetailResponse {
  return {
    summary: {
      canonical_creator_key: CREATOR_KEY,
      display_name: CREATOR_NAME,
      normalized_roles: ['writer'],
      average_rating: 4.5,
      ratings_count: 4,
      read_unrated_count: 3,
      upcoming_count: 2,
    },
    coverage: summariesPayload().coverage,
    role_stats: [{ role: 'writer', issue_count: 7, rated_issue_count: 4, average_rating: 4.5 }],
    series_groups: [],
    series_groups_total: 0,
    series_groups_complete: true,
    rated_issues: [],
    rated_population_scope: 'headline_roles_only',
    headline_roles: ['writer'],
    read_unrated_issues: [],
    upcoming_issues: [],
    next_cursor: null,
    rating_distribution: null,
    insights: {
      min_series_sample: 3,
      series_sample_met: false,
      series_message: null,
      excluded_incomplete_series_count: 0,
      individual_issue_limit: 6,
      individual_issues_combined: true,
      strongest_series: null,
      weakest_series: null,
      most_rated_series: null,
      highest_rated_issues: [
        {
          issue_id: currentIssueId,
          issue_number: '1',
          thread_id: threadId,
          thread_title: threadTitle,
          effective_rating: 5,
          roles: ['writer'],
          sort_key: '0',
        },
        ...examples.map((issue, index) => ({
          issue_id: issue.id,
          issue_number: issue.issue_number,
          thread_id: threadId,
          thread_title: threadTitle,
          effective_rating: 4.5 - index * 0.5,
          roles: ['writer'],
          sort_key: String(index + 1),
        })),
      ],
      lowest_rated_issues: [],
    },
  }
}

function issueCard(issueId: number, threadId: number, threadTitle: string, issueNumber: string): IssueCard {
  return {
    issue_id: issueId,
    thread_id: threadId,
    thread_title: threadTitle,
    issue_number: issueNumber,
    status: 'read',
    rating: 4.5,
    mapping_state: 'confirmed',
    has_confirmed_identity: true,
    cover_image_url: null,
  }
}

async function listIssues(page: Page, threadId: number): Promise<IssueRow[]> {
  const headers = await authHeaders(page)
  const response = await page.request.get(`/api/v2/threads/${threadId}/issues?page_size=100`, { headers })
  expect(response.ok()).toBeTruthy()
  // SAFETY: the response body matches the thread issues list contract.
  const data = (await response.json()) as { issues: IssueRow[] }
  return data.issues
}

async function installRoutes(page: Page, threadTitle: string): Promise<void> {
  await page.route('**/v2/threads/*/readingOrders', (route) =>
    route.fulfill({ json: { reading_orders: [] } }),
  )
  await page.route('**/v2/threads/*/connections', (route) =>
    route.fulfill({ json: { connected_threads: [] } }),
  )
  await page.route('**/v2/threads/*/reading-order-group-memberships', (route) =>
    route.fulfill({ json: [] }),
  )
  await page.route('**/v2/issues/*/reader-context', (route) =>
    route.fulfill({
      json: {
        issue_id: 0,
        series: {
          identity_source: 'comicvine',
          canonical_series_id: 'series-5998',
          series_name: threadTitle,
          average_rating: null,
          ratings_count: 0,
          previous_issue: null,
          recent_ratings: [],
          highest_rating: null,
          lowest_rating: null,
        },
        crossovers: [],
        local_chain: { issues: [], edges: [] },
      },
    }),
  )
  await page.route('**/v1/issues/*/comicvine', (route) =>
    route.fulfill({ json: baseIntelligence() }),
  )
  await page.route('**/v2/issues/*/comicvine', (route) =>
    route.fulfill({ json: baseIntelligence() }),
  )
  await page.route('**/v2/comicvine/issues/*/identity', (route) =>
    route.fulfill({
      json: {
        issue_id: 1,
        thread_id: 1,
        thread_title: threadTitle,
        has_confirmed_identity: true,
        confirmed_mappings: [],
        candidate_mappings: [],
        has_unresolved: false,
      },
    }),
  )
  await page.route('**/api/v2/creators/summaries*', (route) =>
    route.fulfill({ json: summariesPayload() }),
  )
}

async function enterRatingView(page: Page, threadTitle: string): Promise<number> {
  const rollResponse = page.waitForResponse((response) => {
    if (response.request().method() !== 'POST') return false
    return new URL(response.url()).pathname.endsWith('/roll/offer')
  })
  await gotoRollPage(page)
  await page.locator('#main-die-3d').click()
  await page.getByRole('button', { name: 'Read it', exact: true }).click()
  await expect(page.locator('#rating-input')).toBeVisible({ timeout: 20000 })
  const offer = await rollResponse
  // SAFETY: the native roll offer response contract includes issue_id.
  const payload = (await offer.json()) as { issue_id?: number | null; next_issue_id?: number | null }
  const issueId = payload.issue_id ?? payload.next_issue_id
  if (issueId == null) throw new Error('roll offer did not select an issue')
  return issueId
}

async function exerciseCreatorAnalytics(page: Page, viewport: { width: number; height: number }): Promise<void> {
  await page.setViewportSize(viewport)
  const threadTitle = 'Creator Analytics Thread'
  const thread = await createThread(page, {
    title: threadTitle,
    issues_remaining: 3,
    total_issues: 3,
  })
  await installRoutes(page, threadTitle)

  const requests: ObservedRequest[] = []
  page.on('request', (request) => {
    requests.push({ method: request.method(), url: request.url() })
  })

  const currentIssueId = await enterRatingView(page, threadTitle)
  expect(requests.filter((request) => request.method === 'POST' && request.url.includes('/roll/offer'))).toHaveLength(1)

  const issues = await listIssues(page, thread.id)
  const examples = issues.filter((issue) => issue.id !== currentIssueId).slice(0, 2)
  expect(examples).toHaveLength(2)

  const detailRequests: string[] = []
  const cardBatches: number[][] = []
  await page.route(
    /\/api\/v2\/creators\/(?!summaries\b|team-chemistry\b)[^/?]+/,
    (route: Route) => {
      detailRequests.push(route.request().url())
      route.fulfill({ json: detailPayload(currentIssueId, examples, thread.id, threadTitle) })
    },
  )
  await page.route('**/api/v2/issues/cards', async (route: Route) => {
    // SAFETY: the issue-card service always posts { issue_ids: number[] }.
    const body = route.request().postDataJSON() as { issue_ids: number[] }
    cardBatches.push(body.issue_ids)
    await route.fulfill({
      json: {
        items: body.issue_ids.map((issueId) => {
          const issue = issues.find((candidate) => candidate.id === issueId)
          return issueCard(issueId, thread.id, threadTitle, issue?.issue_number ?? '?')
        }),
      },
    })
  })

  // Summary metrics are visible immediately; examples stay collapsed.
  const creatorRow = page.getByTestId('creator-row').filter({ hasText: CREATOR_NAME })
  await expect(creatorRow).toBeVisible()
  await expect(creatorRow.getByRole('link', { name: `View creator ${CREATOR_NAME}` })).toBeVisible()
  await expect(creatorRow).toContainText('writer')
  await expect(creatorRow).toContainText('4.5')
  await expect(creatorRow.getByLabel('Average rating 4.5 out of 5 from 4 ratings')).toBeVisible()
  await expect(creatorRow).toContainText('4 rated')
  await expect(creatorRow).toContainText('3 read, unrated')
  await expect(creatorRow).toContainText('2 unread')
  expect(detailRequests).toHaveLength(0)
  expect(cardBatches).toHaveLength(0)

  const providerRequestsBefore = requests.filter((request) => request.url.includes('/comicvine')).length
  const patchesBefore = requests.filter(
    (request) => request.method === 'PATCH' && request.url.includes('/api/v2/issues/'),
  ).length

  await page.getByRole('button', { name: `Show other comics rated by ${CREATOR_NAME}` }).click()
  await expect(page.getByRole('list', { name: 'Highest rated other comics by this creator' })).toBeVisible()
  await expect(detailRequests).toHaveLength(1)
  expect(detailRequests[0]).toContain(encodeURIComponent(CREATOR_KEY))
  expect(detailRequests[0]).toContain('limit=1')
  const exampleList = page.getByRole('list', { name: 'Highest rated other comics by this creator' })
  await expect(exampleList.getByTestId(`issue-card-trigger-${examples[0].id}`)).toBeVisible()
  await expect(exampleList.getByTestId(`issue-card-trigger-${examples[1].id}`)).toBeVisible()
  await expect(exampleList.getByTestId(`issue-card-trigger-${currentIssueId}`)).toHaveCount(0)

  expect(cardBatches).toHaveLength(1)
  expect([...cardBatches[0]].sort((a, b) => a - b)).toEqual(examples.map((issue) => issue.id).sort((a, b) => a - b))
  expect(cardBatches[0]).not.toContain(currentIssueId)

  const providerRequestsAfter = requests.filter((request) => request.url.includes('/comicvine')).length
  const patchesAfter = requests.filter(
    (request) => request.method === 'PATCH' && request.url.includes('/api/v2/issues/'),
  ).length
  expect(providerRequestsAfter).toBe(providerRequestsBefore)
  expect(patchesAfter).toBe(patchesBefore)

  // The example row deep-links to the exact canonical issue and Back restores
  // the same pending read without another roll.
  const firstExample = examples[0]
  const exampleLink = page.getByRole('link', { name: 'Open details' }).first()
  await expect(exampleLink).toHaveAttribute(
    'href',
    `/thread/${thread.id}?issue=${firstExample.id}#issue-${firstExample.id}`,
  )
  await exampleLink.click()
  await expect(page).toHaveURL(
    new RegExp(`/thread/${thread.id}\\?issue=${firstExample.id}#issue-${firstExample.id}$`),
  )
  await page.goBack()
  await expect(page.locator('#rating-input')).toBeVisible({ timeout: 20000 })
  await expect(page.getByTestId('comic-header-title')).toContainText(threadTitle)

  // Creator-name navigation lands on the canonical detail page; Back restores
  // the same selected/pending issue and never re-rolls.
  await page.getByRole('link', { name: `View creator ${CREATOR_NAME}` }).click()
  await expect(page).toHaveURL(/\/creators\/creator(%3A|:)700$/)
  await expect(page.getByRole('heading', { name: CREATOR_NAME })).toBeVisible()
  await page.goBack()
  await expect(page.locator('#rating-input')).toBeVisible({ timeout: 20000 })
  await expect(page.getByTestId('comic-header-title')).toContainText(threadTitle)
  expect(requests.filter((request) => request.method === 'POST' && request.url.includes('/roll/offer'))).toHaveLength(1)

  const overflow = await page.evaluate(() => {
    const doc = document.scrollingElement ?? document.documentElement
    return { scrollWidth: doc.scrollWidth, clientWidth: doc.clientWidth }
  })
  expect(overflow.scrollWidth).toBeLessThanOrEqual(overflow.clientWidth + 1)
}

test.describe('Issue #5998: creator analytics on the selected Roll issue', () => {
  test('desktop shows creator metrics, lazy rated examples and preserves the pending issue', async ({
    authenticatedPage,
  }) => {
    await exerciseCreatorAnalytics(authenticatedPage, DESKTOP_VIEWPORT)
  })

  test('phone shows the same creator metrics, lazy examples and pending-issue return', async ({
    authenticatedPage,
  }) => {
    await exerciseCreatorAnalytics(authenticatedPage, PHONE_VIEWPORT)
  })
})
