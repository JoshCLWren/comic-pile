/**
 * Browser coverage for #7635: opening an issue that has no ComicVine details
 * makes zero `metadata:refresh` requests and shows one quiet empty line.
 */
import { expect, type Page } from '@playwright/test'
import type { ComicVineIssueIntelligence } from '../services/api-comicvine'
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

async function openUnhydratedComicIdentity(page: Page): Promise<{ refreshCalls: number }> {
  const calls = { refreshCalls: 0 }
  await page.setViewportSize(DESKTOP_VIEWPORT)
  await createThread(page, {
    title: 'Quiet Details Thread',
    issues_remaining: 3,
    total_issues: 3,
  })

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
    route.fulfill({ json: minimalReaderContext() }),
  )
  await page.route('**/v2/issues/*/comicvine', (route) =>
    route.fulfill({ json: intelligence() }),
  )
  await page.route('**/v2/comicvine/issues/*/identity', (route) =>
    route.fulfill({ json: confirmedIdentity() }),
  )
  // Count anything that would call the provider from the view path.
  await page.route(/\/api\/v2\/comicvine\/issues\/\d+\/metadata:refresh/, async (route) => {
    calls.refreshCalls += 1
    await route.fulfill({
      json: {
        issue_id: 1,
        refreshed: false,
        comicvine_issue_id: '100',
        outcome: 'invalid_response',
        retry_after_seconds: null,
      },
    })
  })

  await gotoRollPage(page)
  await page.locator('#main-die-3d').click()
  await expect(page.getByTestId('rating-pillars-grid')).toBeVisible({ timeout: 15000 })
  return calls
}

test.describe('issue #7635: opening an unhydrated issue never calls ComicVine', () => {
  test('zero metadata:refresh requests and a quiet empty state', async ({ authenticatedPage }) => {
    const page = authenticatedPage
    const calls = await openUnhydratedComicIdentity(page)

    await expect(page.getByTestId('creator-status-not_hydrated')).toHaveText(
      "Creator details aren't available yet.",
    )
    await expect(page.getByTestId('creator-status-hydrating')).toHaveCount(0)
    // A non-admin reader gets no retry control on the reading screen.
    await expect(page.getByTestId('creator-metadata-retry')).toHaveCount(0)
    // Give any (wrong) automatic request time to appear before asserting none.
    await page.waitForTimeout(500)
    expect(calls.refreshCalls).toBe(0)
  })
})
