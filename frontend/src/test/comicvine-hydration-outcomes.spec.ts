/**
 * Focused browser coverage for the explicit ComicVine Retry contract (#5923).
 *
 * Each case opens a deliberately selected exact issue whose credits are not
 * hydrated, presses the one visible Retry, and asserts the truthful terminal
 * copy plus the button's availability. No route here starts a request on its
 * own: every refresh comes from the reader's click.
 */
import { expect, type Page } from '@playwright/test'
import type {
  ComicVineHydrationOutcome,
  ComicVineIssueIntelligence,
  MetadataRefreshResponse,
} from '../services/api-comicvine'
import { test } from './fixtures'
import { createThread, gotoRollPage } from './helpers'

const DESKTOP_VIEWPORT = { width: 1280, height: 900 }

function intelligence(): ComicVineIssueIntelligence {
  return {
    comicvine_issue_id: '100',
    comicvine_url: null,
    series_name: 'Hydration Series',
    series_id: 1,
    issue_number: '1',
    name: 'Hydration Issue',
    description: null,
    image_url: null,
    cover_date: null,
    store_date: null,
    creators: [],
    story_arcs: [],
    metadata_status: 'needs_hydration',
    refresh_retry_after_seconds: null,
  }
}

function confirmedIdentity() {
  return {
    issue_id: 1,
    thread_id: 1,
    thread_title: 'Hydration Thread',
    has_confirmed_identity: true,
    confirmed_mappings: [],
    candidate_mappings: [],
    has_unresolved: false,
  }
}

function minimalReaderContext() {
  return {
    issue_id: 100,
    series: {
      identity_source: 'comicvine',
      canonical_series_id: 'series-1',
      series_name: 'Hydration Series',
      average_rating: null,
      ratings_count: 0,
      previous_issue: null,
      recent_ratings: [],
      highest_rating: null,
      lowest_rating: null,
    },
    crossovers: [],
    local_chain: { issues: [], edges: [] },
  }
}

function refreshResponse(
  outcome: ComicVineHydrationOutcome,
  retryAfterSeconds: number | null = null,
): MetadataRefreshResponse {
  return {
    issue_id: 1,
    refreshed: outcome === 'complete' || outcome === 'no_credits',
    comicvine_issue_id: '100',
    outcome,
    retry_after_seconds: retryAfterSeconds,
  }
}

async function openUnhydratedComicIdentity(
  page: Page,
  title: string,
  outcome: ComicVineHydrationOutcome,
  retryAfterSeconds: number | null,
  refreshCalls: { count: number },
): Promise<void> {
  await page.setViewportSize(DESKTOP_VIEWPORT)
  await createThread(page, {
    title,
    format: 'Comic',
    issues_remaining: 3,
    total_issues: 3,
  })

  await page.route('**/v2/threads/*/readingOrders', (route) =>
    route.fulfill({ json: { reading_orders: [] } }),
  )
  await page.route('**/v1/threads/*/connected', (route) =>
    route.fulfill({ json: { connected_threads: [] } }),
  )
  await page.route('**/v2/threads/*/reading-order-group-memberships', (route) =>
    route.fulfill({ json: [] }),
  )
  await page.route('**/v2/issues/*/reader-context', (route) =>
    route.fulfill({ json: minimalReaderContext() }),
  )
  await page.route('**/v2/issues/*/comicvine', (route) =>
    route.fulfill({ json: intelligence() }),
  )
  await page.route('**/v2/comicvine/issues/*/identity', (route) =>
    route.fulfill({ json: confirmedIdentity() }),
  )
  await page.route(/\/api\/v2\/comicvine\/issues\/\d+\/metadata:refresh/, async (route) => {
    refreshCalls.count += 1
    await route.fulfill({ json: refreshResponse(outcome, retryAfterSeconds) })
  })

  await gotoRollPage(page)
  await page.locator('#main-die-3d').click()
  await expect(page.locator('[data-roll-pool]')).toBeVisible({ timeout: 20000 })
  await page.getByText(title, { exact: true }).first().click()
  await expect(page.getByTestId('rating-pillars-grid')).toBeVisible({ timeout: 15000 })
  await expect(page.getByTestId('creator-status-not_hydrated')).toBeVisible()
}

test.describe('issue #5923: explicit ComicVine Retry and truthful outcomes', () => {
  test('complete renders success copy, never a failure', async ({ authenticatedPage }) => {
    const page = authenticatedPage
    const calls = { count: 0 }
    await openUnhydratedComicIdentity(page, 'Hydration Complete Thread', 'complete', null, calls)
    await page.getByTestId('creator-metadata-retry').click()
    await expect(page.getByTestId('creator-status-complete')).toHaveTextContent(
      'Creator credits refresh completed.',
    )
    await expect(page.getByTestId('creator-status-failed')).toHaveCount(0)
    await expect(page.getByTestId('creator-metadata-retry')).toHaveCount(0)
    expect(calls.count).toBe(1)
  })

  test('no_credits renders the truthful empty state with no Retry', async ({ authenticatedPage }) => {
    const page = authenticatedPage
    const calls = { count: 0 }
    await openUnhydratedComicIdentity(page, 'Hydration No Credits Thread', 'no_credits', null, calls)
    await page.getByTestId('creator-metadata-retry').click()
    await expect(page.getByTestId('creator-status-no_credits')).toHaveTextContent(
      'ComicVine currently has no creator credits',
    )
    await expect(page.getByTestId('creator-metadata-retry')).toHaveCount(0)
    expect(calls.count).toBe(1)
  })

  test('rate_limited communicates the delay and locks Retry', async ({ authenticatedPage }) => {
    const page = authenticatedPage
    const calls = { count: 0 }
    await openUnhydratedComicIdentity(page, 'Hydration Rate Limit Thread', 'rate_limited', 45, calls)
    await page.getByTestId('creator-metadata-retry').click()
    await expect(page.getByTestId('creator-status-rate_limited')).toContainText('Try again in 45s.')
    const retry = page.getByTestId('creator-metadata-retry')
    await expect(retry).toBeDisabled()
    await expect(retry).toContainText('Retry in 45s')
    expect(calls.count).toBe(1)
  })

  test('failure outcomes stay retryable with distinct truthful copy', async ({ authenticatedPage }) => {
    const page = authenticatedPage
    const calls = { count: 0 }
    await openUnhydratedComicIdentity(page, 'Hydration Failure Thread', 'invalid_response', null, calls)
    await page.getByTestId('creator-metadata-retry').click()
    await expect(page.getByTestId('creator-status-invalid_response')).toHaveTextContent(
      'ComicVine returned an invalid response. Try again.',
    )
    const retry = page.getByTestId('creator-metadata-retry')
    await expect(retry).toBeEnabled()
    await expect(retry).toHaveTextContent('Retry refresh')
    expect(calls.count).toBe(1)
  })
})
